use std::sync::Arc;

use launcher_api::{AppContent, ContentFilters, ContentPage, PackSource, CONTENT_PAGE_SIZE};
use launcher_content::{Curseforge, CurseforgeKey, Modrinth, Remembering, Searches};
use launcher_core::time::seconds_now;
use launcher_game::{
    crash_report_lines, crash_reports, game_logs_folder, AiClientRules, Game, LinesAsked,
    LinesFrom, Mask, Permission, Settings,
};
use launcher_install::{InstallError, Installer, Installers, InstanceId, Instances};
use serde_json::{json, Value};

use crate::{
    asked::{content_loader, Answer, Asked, Call, Nothing, Question, Run, Said, Site},
    permission::{Needs, Player, ToolArea, Verdict},
    told,
    tools::{Tool, TOOLS},
};

const TURNED_OFF: &str = "The player has not turned on AI clients in the Createrington Launcher. Ask them to turn it on under Settings, Integrations, then try again.";
const UNREADABLE: &str = "The launcher could not read the call.";
const DECLINED: &str = "The Createrington Launcher asked the player, who did not allow it.";
const UNANSWERED: &str = "The Createrington Launcher asked the player and got no answer. Ask them to look at the launcher's window, then try again.";
const NO_LOG: &str =
    "The launcher keeps no game log of this instance: its game has not run from this launcher yet.";
const NO_EARLIER_LOG: &str =
    "The launcher keeps no game log of a run before the last one of this instance.";
const NO_REPORT: &str = "The game has left no crash report in this instance.";
const NO_SUCH_REPORT: &str =
    "This instance has no crash report of that name. game_log lists the ones it has.";
pub(crate) const LINES_UNASKED: u32 = 200;
pub(crate) const MOST_LINES: u32 = 1000;

type Asking<'a, A> = Remembering<'a, launcher_content::Site<'a, &'a A>>;

struct Unanswered(String);

impl From<InstallError> for Unanswered {
    fn from(error: InstallError) -> Self {
        Self(error.to_string())
    }
}

fn unread(error: std::io::Error) -> Unanswered {
    Unanswered(format!("The launcher could not read the file: {error}."))
}

/// What of the running launcher the tools reach. `app` is the main app as the signed-in player, `player` is where a question to the player goes.
pub struct Launcher<'a, A, P> {
    pub settings: &'a Settings,
    pub instances: &'a Instances,
    pub installers: &'a Installers,
    pub game: &'a Game,
    pub mask: &'a Mask,
    pub app: &'a A,
    pub modrinth: &'a Modrinth,
    pub curseforge_key: &'a Arc<CurseforgeKey>,
    pub searches: &'a Searches,
    pub player: &'a P,
}

impl<'a, A: PackSource + AppContent, P: Player> Launcher<'a, A, P> {
    /// Answers a question as the process on stdio handed it over, in the text that process hands back. Nothing is called while the player has AI clients turned off, and a tool that needs a permission only as far as the player gave it.
    pub async fn answer(&self, question: &str) -> String {
        let answer = match serde_json::from_str::<Question>(question) {
            Ok(Question::Call(call)) => Some(self.answer_to(call).await),
            Ok(Question::Tools) => None,
            Err(_) => Some(Answer::Failed(UNREADABLE.to_owned())),
        };
        let rules = self.settings.ai_client_rules().await;
        Said {
            answer,
            withheld: Some(withheld_by(&rules)),
        }
        .written()
    }

    // `None` once the player lets the call through.
    async fn refusal_of(
        &self,
        name: &str,
        area: ToolArea,
        rules: &AiClientRules,
    ) -> Option<&'static str> {
        match area.permission(rules) {
            Permission::Allow => None,
            Permission::Off => {
                log::info!("an AI client called {name}, which the player keeps off, refused");
                Some(area.turned_off())
            }
            Permission::Ask => match self.player.asked(area).await {
                Verdict::Allowed => {
                    log::info!("the player allowed an AI client to call {name}");
                    None
                }
                Verdict::Declined => {
                    log::info!("the player did not allow an AI client to call {name}");
                    Some(DECLINED)
                }
                Verdict::Unanswered => {
                    log::info!("the player did not answer whether an AI client may call {name}");
                    Some(UNANSWERED)
                }
            },
        }
    }

    async fn answer_to(&self, call: Call) -> Answer {
        let name = call.name.clone();
        let rules = self.settings.ai_client_rules().await;
        if !rules.served {
            log::info!("an AI client called {name} while AI clients are off, refused");
            return Answer::Failed(TURNED_OFF.to_owned());
        }
        let Some(tool) = Tool::named(&name) else {
            log::warn!("an AI client called {name}, which is no tool");
            return Answer::Failed(format!("This launcher has no tool named {name}."));
        };
        let asked = match Asked::of(call) {
            Ok(asked) => asked,
            Err(why) => {
                log::info!("an AI client called {name} with arguments it does not take: {why}");
                return Answer::Failed(format!("The arguments of {name} are not right: {why}."));
            }
        };
        if let Needs::Permission(area) = tool.needs {
            if let Some(refusal) = self.refusal_of(&name, area, &rules).await {
                return Answer::Failed(refusal.to_owned());
            }
        }
        log::info!("an AI client called {name}");
        match self.answered(asked).await {
            Ok(told) => Answer::Done(told::without_nulls(told)),
            Err(Unanswered(why)) => {
                log::info!("the call of {name} by an AI client has no answer: {why}");
                Answer::Failed(why)
            }
        }
    }

    async fn answered(&self, asked: Asked) -> Result<Value, Unanswered> {
        match asked {
            Asked::InstancesList(Nothing {}) => Ok(self.instances().await?),
            Asked::InstanceContents(of) => {
                let installer = self.installer(&of.instance).await?;
                let curseforge = self.curseforge();
                let contents = installer
                    .listing()
                    .contents(self.app, self.modrinth, &curseforge, false)
                    .await?;
                Ok(told::contents(&contents.items, of.kind))
            }
            Asked::ContentSearch(search) => {
                let installer = self.installer(&search.instance).await?;
                let filters = ContentFilters {
                    sort: search.sort,
                    ..ContentFilters::default()
                };
                let hits = installer
                    .manage()
                    .content_search(
                        &self.asking(search.site),
                        search.kind.content(),
                        &search.text,
                        filters,
                        page_of(search.page),
                    )
                    .await?;
                Ok(told::hits(&hits))
            }
            Asked::ContentDetails(project) => {
                let installer = self.installer(&project.instance).await?;
                let details = installer
                    .manage()
                    .content_details(&self.asking(project.site), &project.project_id)
                    .await?;
                Ok(told::details(&details))
            }
            Asked::ContentVersions(files) => {
                let installer = self.installer(&files.instance).await?;
                let level = self.settings.release_level().await;
                let versions = installer
                    .manage()
                    .content_versions(
                        &self.asking(files.site),
                        &files.project_id,
                        page_of(files.page),
                        level,
                    )
                    .await?;
                Ok(told::versions(&versions))
            }
            Asked::ContentUpdates(of) => {
                let installer = self.installer(&of.instance).await?;
                let level = self.settings.release_level().await;
                let updates = installer
                    .manage()
                    .content_updates_of_both(&self.curseforge(), self.modrinth, false, level)
                    .await?;
                Ok(told::updates(&updates))
            }
            Asked::ModpackSearch(search) => {
                let filters = ContentFilters {
                    sort: search.sort,
                    loader: search.loader.map(content_loader),
                    minecraft_version: search.minecraft_version,
                    ..ContentFilters::default()
                };
                let hits = self
                    .installers
                    .catalog()
                    .search_packs(
                        &self.asking(search.site),
                        &search.text,
                        filters,
                        page_of(search.page),
                    )
                    .await?;
                Ok(told::pack_hits(&hits))
            }
            Asked::ModpackDetails(project) => {
                let details = self
                    .installers
                    .catalog()
                    .pack_details(&self.asking(project.site), &project.project_id)
                    .await?;
                Ok(told::details(&details))
            }
            Asked::ModpackVersions(files) => {
                let versions = self
                    .installers
                    .catalog()
                    .pack_versions(
                        &self.asking(files.site),
                        &files.project_id,
                        page_of(files.page),
                    )
                    .await?;
                Ok(told::pack_versions(&versions))
            }
            Asked::MinecraftVersions(Nothing {}) => {
                Ok(self.installers.minecraft_versions().await?.into())
            }
            Asked::LoaderVersions(of) => {
                let versions = self
                    .installers
                    .loader_versions(of.loader, &of.minecraft_version)
                    .await?;
                Ok(told::loader_versions(&versions))
            }
            Asked::Diagnostics(Nothing {}) => Ok(Value::String(
                self.game
                    .diagnostics(self.installers, self.instances, self.mask)
                    .await,
            )),
            Asked::GameLog(of) => {
                let instance = self.instances.find(&of.instance).await?;
                let run = of.run.unwrap_or(Run::Last);
                let (kept, missing) = match run {
                    Run::Last => (launcher_game::Run::Last, NO_LOG),
                    Run::Previous => (launcher_game::Run::Previous, NO_EARLIER_LOG),
                };
                let missing = || Unanswered(missing.to_owned());
                let file = self.game.log_file(&instance, kept).await;
                let file = file.map_err(unread)?.ok_or_else(missing)?;
                let now = seconds_now();
                let mut told = told::log_file(&file, now);
                if let Some(asked) =
                    lines_asked(of.lines, of.from_line, of.containing, LinesFrom::End)
                {
                    let lines = self.game.log_lines(&instance, kept, asked, self.mask).await;
                    let lines = lines.map_err(unread)?.ok_or_else(missing)?;
                    told = told::joined(told, told::lines(&lines));
                }
                let reports = crash_reports(&instance).await.map_err(unread)?;
                let logs = game_logs_folder(&instance);
                Ok(told::joined(
                    told,
                    json!({
                        "run": run.name(),
                        "running": self.game.is_running(&instance.id),
                        "game_logs_folder": logs.to_string_lossy(),
                        "crash_reports": told::crash_reports(&reports, now),
                    }),
                ))
            }
            Asked::CrashReport(of) => {
                let instance = self.instances.find(&of.instance).await?;
                let reports = crash_reports(&instance).await.map_err(unread)?;
                let (found, missing) = match &of.name {
                    Some(name) => (
                        reports.iter().find(|report| report.name == *name),
                        NO_SUCH_REPORT,
                    ),
                    None => (reports.first(), NO_REPORT),
                };
                let missing = || Unanswered(missing.to_owned());
                let report = found.ok_or_else(missing)?;
                let now = seconds_now();
                let mut told = told::log_file(&report.file, now);
                if let Some(asked) =
                    lines_asked(of.lines, of.from_line, of.containing, LinesFrom::Start)
                {
                    let lines = crash_report_lines(&instance, &report.name, asked, self.mask).await;
                    let lines = lines.map_err(unread)?.ok_or_else(missing)?;
                    told = told::joined(told, told::lines(&lines));
                }
                let others = reports.iter().filter(|other| other.name != report.name);
                Ok(told::joined(
                    told,
                    json!({
                        "name": report.name,
                        "other_reports": told::crash_reports(others, now),
                    }),
                ))
            }
        }
    }

    async fn instances(&self) -> Result<Value, InstallError> {
        let running = self.game.running();
        let mut told = Vec::new();
        for instance in self.instances.list().await? {
            // An instance whose record cannot be read is still one the player has: it is told without its game.
            let state = self
                .installers
                .of(&instance)
                .versions()
                .installed_state()
                .await
                .ok();
            let runs = running.as_ref() == Some(&instance.id);
            told.push(told::instance(&instance, state.as_ref(), runs));
        }
        Ok(Value::Array(told))
    }

    async fn installer(&self, instance: &InstanceId) -> Result<Arc<Installer>, InstallError> {
        Ok(self.installers.of(&self.instances.find(instance).await?))
    }

    fn curseforge(&self) -> Curseforge<&'a A> {
        Curseforge::with_key(self.app, Arc::clone(self.curseforge_key))
    }

    fn asking(&self, site: Site) -> Asking<'a, A> {
        self.searches.remembering(match site {
            Site::Curseforge => launcher_content::Site::Curseforge(self.curseforge()),
            Site::Modrinth => launcher_content::Site::Modrinth(self.modrinth),
        })
    }
}

fn withheld_by(rules: &AiClientRules) -> Vec<String> {
    TOOLS
        .iter()
        .filter(|tool| match tool.needs {
            Needs::Permission(area) => area.permission(rules) == Permission::Off,
            Needs::Nothing => false,
        })
        .map(|tool| tool.name.to_owned())
        .collect()
}

fn lines_asked(
    lines: Option<u32>,
    from_line: Option<u32>,
    containing: Option<String>,
    otherwise: LinesFrom,
) -> Option<LinesAsked> {
    let containing = containing.filter(|text| !text.is_empty());
    if lines.is_none() && from_line.is_none() && containing.is_none() {
        return None;
    }
    let most = lines.unwrap_or(LINES_UNASKED).clamp(1, MOST_LINES);
    Some(LinesAsked {
        from: from_line.map_or(otherwise, |line| LinesFrom::Line(line as usize)),
        most: most as usize,
        containing,
    })
}

fn page_of(page: u32) -> ContentPage {
    ContentPage {
        page,
        limit: CONTENT_PAGE_SIZE,
    }
}

#[cfg(test)]
mod tests {
    use std::{
        future::Future,
        path::Path,
        pin::Pin,
        sync::atomic::{AtomicUsize, Ordering},
    };

    use super::*;
    use launcher_api::{
        ApiError, AppSession, Build, ContentCategory, ContentFile, ContentFileBatch, ContentFiles,
        ContentFingerprints, ContentKind, ContentProjectDetails, ContentProjects, ContentQuery,
        ContentSearch, ContentTarget, Pack, PackFiles,
    };
    use launcher_content::{KeyStore, KeyStoreError};
    use launcher_core::config::Channel;
    use launcher_game::{LauncherChange, PreferencesChange};
    use launcher_install::{AppHost, PackSites};
    use launcher_testing::Scratch;

    struct NoSession;

    impl AppSession for NoSession {
        fn bearer(&self) -> Pin<Box<dyn Future<Output = Option<String>> + Send + '_>> {
            Box::pin(async { None })
        }

        fn refused<'a>(&'a self, _: &'a str) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>> {
            Box::pin(async {})
        }
    }

    struct NoKey;

    impl KeyStore for NoKey {
        fn load(&self) -> Result<Option<String>, KeyStoreError> {
            Ok(None)
        }

        fn save(&self, _: &str) -> Result<(), KeyStoreError> {
            Ok(())
        }

        fn clear(&self) -> Result<(), KeyStoreError> {
            Ok(())
        }
    }

    struct NoApp;

    impl PackSource for NoApp {
        async fn latest_pack(&self, _: &str) -> Result<Pack, ApiError> {
            Err(ApiError::NoSession)
        }

        async fn pack_release(&self, _: &str, _: &str) -> Result<Option<Pack>, ApiError> {
            Err(ApiError::NoSession)
        }

        async fn resolve_pack_files(&self, _: &[u64]) -> Result<PackFiles, ApiError> {
            Err(ApiError::NoSession)
        }
    }

    impl AppContent for NoApp {
        async fn search_content(&self, _: &ContentQuery) -> Result<ContentSearch, ApiError> {
            Err(ApiError::NoSession)
        }

        async fn content_projects(&self, _: &[u64]) -> Result<ContentProjects, ApiError> {
            Err(ApiError::NoSession)
        }

        async fn content_files(
            &self,
            _: u64,
            _: &ContentTarget,
            _: ContentPage,
        ) -> Result<ContentFiles, ApiError> {
            Err(ApiError::NoSession)
        }

        async fn content_file(&self, _: u64) -> Result<ContentFile, ApiError> {
            Err(ApiError::NoSession)
        }

        async fn content_files_by_id(&self, _: &[u64]) -> Result<ContentFileBatch, ApiError> {
            Err(ApiError::NoSession)
        }

        async fn content_project(&self, _: u64) -> Result<ContentProjectDetails, ApiError> {
            Err(ApiError::NoSession)
        }

        async fn content_changelog(&self, _: u64, _: u64) -> Result<Option<String>, ApiError> {
            Err(ApiError::NoSession)
        }

        async fn identify_fingerprints(&self, _: &[u32]) -> Result<ContentFingerprints, ApiError> {
            Err(ApiError::NoSession)
        }

        async fn content_categories(
            &self,
            _: &ContentKind,
        ) -> Result<Vec<ContentCategory>, ApiError> {
            Err(ApiError::NoSession)
        }
    }

    struct Says {
        verdict: Verdict,
        asked: AtomicUsize,
    }

    impl Player for Says {
        async fn asked(&self, _: ToolArea) -> Verdict {
            self.asked.fetch_add(1, Ordering::Relaxed);
            self.verdict
        }
    }

    struct Parts {
        player: Says,
        settings: Arc<Settings>,
        instances: Instances,
        installers: Installers,
        game: Game,
        mask: Mask,
        modrinth: Arc<Modrinth>,
        curseforge_key: Arc<CurseforgeKey>,
        searches: Searches,
    }

    impl Parts {
        fn in_folder(root: &Path) -> Self {
            let nowhere = launcher_testing::unreachable_url();
            let settings = Arc::new(Settings::new(root.join("settings.json")));
            let instances = Instances::new(root, Channel::Dev);
            let modrinth = Arc::new(Modrinth::at(&nowhere).unwrap());
            let app = AppHost {
                base_url: nowhere,
                build: Build {
                    version: "0.6.3".into(),
                    platform: "windows-x86_64".into(),
                },
                session: Arc::new(NoSession),
            };
            let sites = PackSites {
                modrinth: Arc::clone(&modrinth),
                curseforge_key: None,
            };
            Self {
                player: Says {
                    verdict: Verdict::Declined,
                    asked: AtomicUsize::new(0),
                },
                installers: Installers::new(root, instances.clone(), app, sites).unwrap(),
                game: Game::new(Arc::clone(&settings), root.join("logs")),
                mask: Mask::of_this_user(),
                curseforge_key: Arc::new(CurseforgeKey::new(Arc::new(NoKey))),
                searches: Searches::new(),
                settings,
                instances,
                modrinth,
            }
        }

        fn launcher(&self) -> Launcher<'_, NoApp, Says> {
            Launcher {
                settings: &self.settings,
                instances: &self.instances,
                installers: &self.installers,
                game: &self.game,
                mask: &self.mask,
                app: &NoApp,
                modrinth: &self.modrinth,
                curseforge_key: &self.curseforge_key,
                searches: &self.searches,
                player: &self.player,
            }
        }

        async fn choose(&self, preferences: PreferencesChange) {
            let change = LauncherChange {
                preferences,
                ..LauncherChange::default()
            };
            self.settings.save_launcher_settings(change).await.unwrap();
        }

        async fn turn_on(&self) {
            self.choose(PreferencesChange {
                ai_clients: Some(true),
                ..PreferencesChange::default()
            })
            .await;
        }

        async fn let_logs(&self, permission: Permission) {
            self.choose(PreferencesChange {
                ai_client_logs: Some(permission),
                ..PreferencesChange::default()
            })
            .await;
        }

        async fn said(&self, question: &str) -> Said {
            let said = self.launcher().answer(question).await;
            serde_json::from_str(&said).unwrap()
        }

        async fn answered(&self, call: &str) -> Answer {
            let said = self.said(&format!(r#"{{"call":{call}}}"#)).await;
            said.answer.unwrap()
        }

        fn times_asked(&self) -> usize {
            self.player.asked.load(Ordering::Relaxed)
        }

        async fn failed(&self, question: &str) -> String {
            match self.answered(question).await {
                Answer::Failed(why) => why,
                Answer::Done(told) => panic!("answered {told}"),
            }
        }
    }

    const LIST: &str = r#"{"name":"instances_list","arguments":{}}"#;

    #[tokio::test]
    async fn nothing_is_answered_until_the_player_turns_ai_clients_on() {
        let root = Scratch::new("mcp-off");
        let parts = Parts::in_folder(&root);

        assert_eq!(parts.failed(LIST).await, TURNED_OFF);
        assert!(!root.join("instances").exists());

        parts.turn_on().await;
        assert!(matches!(parts.answered(LIST).await, Answer::Done(_)));
    }

    #[tokio::test]
    async fn an_instance_is_told_by_its_id_its_name_its_folder_and_where_it_is_from() {
        let root = Scratch::new("mcp-instances");
        let parts = Parts::in_folder(&root);
        parts.turn_on().await;
        let instance = parts.instances.list().await.unwrap().remove(0);

        let Answer::Done(told) = parts.answered(LIST).await else {
            panic!("the instances are not told");
        };
        assert_eq!(told.as_array().unwrap().len(), 1);
        assert_eq!(told[0]["id"], json!(instance.id));
        assert_eq!(told[0]["name"], json!(instance.name));
        let folder = instance.folder().to_string_lossy();
        assert_eq!(told[0]["folder"], json!(folder));
        assert_eq!(told[0]["from"], "createrington");
        assert_eq!(told[0]["running"], false);
        assert!(told[0].get("minecraft_version").is_none());
    }

    #[tokio::test]
    async fn a_call_that_is_no_tool_or_cannot_be_read_says_so() {
        let root = Scratch::new("mcp-unknown");
        let parts = Parts::in_folder(&root);
        parts.turn_on().await;

        assert_eq!(
            parts.failed(r#"{"name":"settings_save"}"#).await,
            "This launcher has no tool named settings_save."
        );
        let unread = parts.said("not a question").await;
        assert_eq!(unread.answer, Some(Answer::Failed(UNREADABLE.to_owned())));

        let wrong = parts
            .failed(r#"{"name":"instance_contents","arguments":{"instance":7}}"#)
            .await;
        assert!(
            wrong.starts_with("The arguments of instance_contents are not right:"),
            "{wrong}"
        );
    }

    const DIAGNOSTICS: &str = r#"{"name":"diagnostics"}"#;

    #[tokio::test]
    async fn a_tool_of_an_area_the_player_keeps_off_is_withheld_and_refused_without_asking() {
        let root = Scratch::new("mcp-logs-off");
        let parts = Parts::in_folder(&root);
        parts.turn_on().await;

        assert_eq!(parts.failed(DIAGNOSTICS).await, ToolArea::Logs.turned_off());
        assert_eq!(parts.times_asked(), 0);
        let tools = parts.said(r#""tools""#).await;
        assert_eq!(tools.answer, None);
        let logs = ["diagnostics", "game_log", "crash_report"].map(str::to_owned);
        assert_eq!(tools.withheld, Some(logs.to_vec()));

        parts.let_logs(Permission::Ask).await;
        assert_eq!(parts.said(r#""tools""#).await.withheld, Some(Vec::new()));
    }

    #[test]
    fn every_tool_of_an_area_is_withheld_or_told_by_the_one_rule_of_that_area() {
        let rules = |logs| AiClientRules { served: true, logs };
        let of_logs: Vec<String> = TOOLS
            .iter()
            .filter(|tool| tool.needs == Needs::Permission(ToolArea::Logs))
            .map(|tool| tool.name.to_owned())
            .collect();
        assert!(of_logs.len() > 1);

        assert_eq!(withheld_by(&rules(Permission::Off)), of_logs);
        assert_eq!(withheld_by(&rules(Permission::Ask)), [] as [String; 0]);
        assert_eq!(withheld_by(&rules(Permission::Allow)), [] as [String; 0]);
    }

    #[tokio::test]
    async fn a_tool_of_an_area_the_player_is_asked_about_is_answered_as_the_player_says() {
        let root = Scratch::new("mcp-logs-ask");
        let mut parts = Parts::in_folder(&root);
        parts.turn_on().await;
        parts.let_logs(Permission::Ask).await;

        assert_eq!(parts.failed(DIAGNOSTICS).await, DECLINED);
        assert_eq!(parts.times_asked(), 1);

        parts.player.verdict = Verdict::Unanswered;
        assert_eq!(parts.failed(DIAGNOSTICS).await, UNANSWERED);

        parts.player.verdict = Verdict::Allowed;
        let Answer::Done(report) = parts.answered(DIAGNOSTICS).await else {
            panic!("the report is not told");
        };
        assert!(report.as_str().is_some_and(|report| !report.is_empty()));
        assert_eq!(parts.times_asked(), 3);
    }

    #[tokio::test]
    async fn a_tool_of_an_area_the_player_allows_is_answered_without_asking() {
        let root = Scratch::new("mcp-logs-allow");
        let parts = Parts::in_folder(&root);
        parts.turn_on().await;
        parts.let_logs(Permission::Allow).await;

        assert!(matches!(parts.answered(DIAGNOSTICS).await, Answer::Done(_)));
        assert_eq!(parts.times_asked(), 0);
    }

    #[tokio::test]
    async fn the_player_is_not_asked_about_a_call_that_is_refused_anyway() {
        let root = Scratch::new("mcp-logs-unasked");
        let parts = Parts::in_folder(&root);
        parts.let_logs(Permission::Ask).await;

        assert_eq!(parts.failed(DIAGNOSTICS).await, TURNED_OFF);

        parts.turn_on().await;
        let wrong = parts
            .failed(r#"{"name":"diagnostics","arguments":{"lines":7}}"#)
            .await;
        assert!(wrong.starts_with("The arguments of diagnostics are not right:"));
        assert_eq!(parts.times_asked(), 0);
    }

    #[tokio::test]
    async fn only_what_reads_nothing_personal_is_answered_without_a_permission() {
        let personal = ["diagnostics", "game_log", "crash_report"];
        for tool in &TOOLS {
            let needs_one = matches!(tool.needs, Needs::Permission(_));
            assert_eq!(needs_one, personal.contains(&tool.name), "{}", tool.name);
        }
    }

    #[tokio::test]
    async fn the_game_log_is_told_by_where_it_lies_and_by_lines_only_when_they_are_asked_for() {
        let root = Scratch::new("mcp-game-log");
        let parts = Parts::in_folder(&root);
        parts.turn_on().await;
        parts.let_logs(Permission::Allow).await;
        let instance = parts.instances.list().await.unwrap().remove(0);
        let log = |more: Value| {
            let arguments = told::joined(json!({ "instance": instance.id }), more);
            json!({ "name": "game_log", "arguments": arguments }).to_string()
        };

        assert_eq!(parts.failed(&log(json!({}))).await, NO_LOG);

        let logs = root.join("logs");
        std::fs::create_dir_all(&logs).unwrap();
        let file = logs.join(format!("game-{}.log", instance.folder_name()));
        std::fs::write(&file, "started\nloading\n[main/ERROR] broke\n").unwrap();
        let reports = instance.folder().join("crash-reports");
        std::fs::create_dir_all(&reports).unwrap();
        std::fs::write(reports.join("crash-1-client.txt"), "why\nwhere\n").unwrap();

        let Answer::Done(told) = parts.answered(&log(json!({}))).await else {
            panic!("the log is not told");
        };
        assert_eq!(told["file"], json!(file.to_string_lossy()));
        assert_eq!(told["size_bytes"], 35);
        assert!(told["written_seconds_ago"].is_u64());
        assert_eq!(told["run"], "last");
        assert_eq!(told["running"], false);
        let game_logs = instance.folder().join("logs");
        assert_eq!(told["game_logs_folder"], json!(game_logs.to_string_lossy()));
        let report = &told["crash_reports"][0];
        assert_eq!(report["name"], "crash-1-client.txt");
        let report_file = reports.join("crash-1-client.txt");
        assert_eq!(report["file"], json!(report_file.to_string_lossy()));
        assert!(told.get("text").is_none());
        assert!(told.get("lines_in_file").is_none());

        let Answer::Done(told) = parts.answered(&log(json!({ "lines": 2 }))).await else {
            panic!("the lines are not told");
        };
        assert_eq!(told["text"], "loading\n[main/ERROR] broke");
        assert_eq!(told["first_line"], 2);
        assert_eq!(told["last_line"], 3);
        assert_eq!(told["lines_in_file"], 3);
        assert_eq!(told["file"], json!(file.to_string_lossy()));

        let found = log(json!({ "containing": "error" }));
        let Answer::Done(told) = parts.answered(&found).await else {
            panic!("the lines are not told");
        };
        assert_eq!(told["text"], "3: [main/ERROR] broke");
        assert_eq!(told["lines_matching"], 1);

        let Answer::Done(told) = parts.answered(&log(json!({ "from_line": 3 }))).await else {
            panic!("the lines are not told");
        };
        assert_eq!(told["text"], "[main/ERROR] broke");

        let earlier = log(json!({ "run": "previous" }));
        assert_eq!(parts.failed(&earlier).await, NO_EARLIER_LOG);
    }

    #[tokio::test]
    async fn a_crash_report_is_told_by_where_it_lies_by_its_name_or_as_the_newest() {
        let root = Scratch::new("mcp-crash-report");
        let parts = Parts::in_folder(&root);
        parts.turn_on().await;
        parts.let_logs(Permission::Allow).await;
        let instance = parts.instances.list().await.unwrap().remove(0);
        let report = |more: Value| {
            let arguments = told::joined(json!({ "instance": instance.id }), more);
            json!({ "name": "crash_report", "arguments": arguments }).to_string()
        };

        assert_eq!(parts.failed(&report(json!({}))).await, NO_REPORT);

        let reports = instance.folder().join("crash-reports");
        std::fs::create_dir_all(&reports).unwrap();
        let file = reports.join("crash-1-client.txt");
        std::fs::write(&file, "why\nwhere\n").unwrap();
        std::fs::write(instance.folder().join("options.txt"), "the player's").unwrap();

        let Answer::Done(told) = parts.answered(&report(json!({}))).await else {
            panic!("the report is not told");
        };
        assert_eq!(told["name"], "crash-1-client.txt");
        assert_eq!(told["file"], json!(file.to_string_lossy()));
        assert_eq!(told["size_bytes"], 10);
        assert_eq!(told["other_reports"], json!([]));
        assert!(told.get("text").is_none());

        let first = report(json!({ "name": "crash-1-client.txt", "lines": 1 }));
        let Answer::Done(told) = parts.answered(&first).await else {
            panic!("the lines are not told");
        };
        assert_eq!(told["text"], "why");
        assert_eq!(told["first_line"], 1);
        assert_eq!(told["last_line"], 1);
        assert_eq!(told["lines_in_file"], 2);

        for no_report in ["../options.txt", "options.txt"] {
            for more in [json!({}), json!({ "lines": 5 })] {
                let named = told::joined(json!({ "name": no_report }), more);
                let why = parts.failed(&report(named)).await;
                assert_eq!(why, NO_SUCH_REPORT, "{no_report}");
            }
        }
    }

    #[tokio::test]
    async fn a_call_about_an_instance_the_player_does_not_have_fails_in_words() {
        let root = Scratch::new("mcp-no-instance");
        let parts = Parts::in_folder(&root);
        parts.turn_on().await;

        let why = parts
            .failed(r#"{"name":"instance_contents","arguments":{"instance":"gone"}}"#)
            .await;
        assert_eq!(why, InstallError::UnknownInstance.to_string());
    }

    #[tokio::test]
    async fn what_an_instance_holds_is_listed_without_asking_a_site() {
        let root = Scratch::new("mcp-contents");
        let parts = Parts::in_folder(&root);
        parts.turn_on().await;
        let instance = parts.instances.list().await.unwrap().remove(0);
        let mods = instance.folder().join("mods");
        std::fs::create_dir_all(&mods).unwrap();
        std::fs::write(mods.join("sodium.jar"), "jar").unwrap();
        std::fs::write(mods.join("lithium.jar.disabled"), "jar").unwrap();

        let question = json!({
            "name": "instance_contents",
            "arguments": { "instance": instance.id, "kind": "mod" },
        });
        let Answer::Done(told) = parts.answered(&question.to_string()).await else {
            panic!("the contents are not told");
        };
        let mut files: Vec<(&str, bool, &str)> = told
            .as_array()
            .unwrap()
            .iter()
            .map(|file| {
                (
                    file["path"].as_str().unwrap(),
                    file["enabled"].as_bool().unwrap(),
                    file["from"].as_str().unwrap(),
                )
            })
            .collect();
        files.sort_unstable();
        assert_eq!(
            files,
            [
                ("mods/lithium.jar.disabled", false, "by_hand"),
                ("mods/sodium.jar", true, "by_hand"),
            ]
        );

        let shaders = json!({
            "name": "instance_contents",
            "arguments": { "instance": instance.id, "kind": "shader" },
        });
        assert_eq!(
            parts.answered(&shaders.to_string()).await,
            Answer::Done(json!([]))
        );
    }
}
