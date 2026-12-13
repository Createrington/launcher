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
    permission::{Asking, Needs, Player, Verdict, Window},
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

type AskedSite<'a, A> = Remembering<'a, launcher_content::Site<'a, &'a A>>;

pub(crate) struct Unanswered(pub(crate) String);

impl From<InstallError> for Unanswered {
    fn from(error: InstallError) -> Self {
        Self(error.to_string())
    }
}

fn unread(error: std::io::Error) -> Unanswered {
    Unanswered(format!("The launcher could not read the file: {error}."))
}

/// What of the running launcher the tools reach. `app` is the main app as the signed-in player, `player` is where a question to the player goes, `window` does what a tool leaves to the window.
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
    pub window: &'a dyn Window,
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
    pub(crate) async fn refusal_of(
        &self,
        name: &str,
        asking: Asking,
        rules: &AiClientRules,
    ) -> Option<&'static str> {
        let area = asking.area;
        match area.permission(rules) {
            Permission::Allow => None,
            Permission::Off => {
                log::info!("the player keeps {name} off, refused");
                Some(area.turned_off())
            }
            Permission::Ask => self.declined(name, asking).await,
        }
    }

    /// `None` once the player, asked in the window, allows the call.
    pub(crate) async fn declined(&self, name: &str, asking: Asking) -> Option<&'static str> {
        match self.player.asked(asking).await {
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
        log::info!("an AI client called {name}");
        if let Some(instance) = asked.instance() {
            if let Err(error) = self.instances.find(instance).await {
                log::info!("the call of {name} by an AI client has no answer: {error}");
                return Answer::Failed(error.to_string());
            }
        }
        let refusal = match tool.needs {
            Needs::Nothing => None,
            Needs::Permission(area) => self.refusal_of(&name, Asking::about(area), &rules).await,
            // Its own question comes once it knows what to name in it. A tool the player keeps off is refused before anything is worked out.
            Needs::PlanAllowed(area) | Needs::AlwaysAsked(area) => match area.permission(&rules) {
                Permission::Off => {
                    log::info!("the player keeps {name} off, refused");
                    Some(area.turned_off())
                }
                Permission::Ask | Permission::Allow => None,
            },
        };
        if let Some(refusal) = refusal {
            return Answer::Failed(refusal.to_owned());
        }
        match Box::pin(self.answered(asked, &rules)).await {
            Ok(told) => Answer::Done(told::without_nulls(told)),
            Err(Unanswered(why)) => {
                log::info!("the call of {name} by an AI client has no answer: {why}");
                Answer::Failed(why)
            }
        }
    }

    async fn answered(&self, asked: Asked, rules: &AiClientRules) -> Result<Value, Unanswered> {
        match asked {
            Asked::ContentChange(change) => Box::pin(self.content_changed(change, rules)).await,
            Asked::GameStart(of) => Box::pin(self.game_started(of)).await,
            Asked::GameStatus(of) => self.game_status(of).await,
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
                // How a start went is known of the last run alone.
                let start = match run {
                    Run::Last => self.game.last_start(&instance.id),
                    Run::Previous => None,
                };
                let told = told::joined(told, self.status(&instance.id, start.as_ref()));
                Ok(told::joined(
                    told,
                    json!({
                        "run": run.name(),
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

    pub(crate) fn curseforge(&self) -> Curseforge<&'a A> {
        Curseforge::with_key(self.app, Arc::clone(self.curseforge_key))
    }

    pub(crate) fn asking(&self, site: Site) -> AskedSite<'a, A> {
        self.searches.remembering(match site {
            Site::Curseforge => launcher_content::Site::Curseforge(self.curseforge()),
            Site::Modrinth => launcher_content::Site::Modrinth(self.modrinth),
        })
    }
}

fn withheld_by(rules: &AiClientRules) -> Vec<String> {
    TOOLS
        .iter()
        .filter(|tool| {
            let area = tool.needs.area();
            area.is_some_and(|area| area.permission(rules) == Permission::Off)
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
mod tests;
