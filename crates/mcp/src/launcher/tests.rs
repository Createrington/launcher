use std::{
    future::Future,
    path::Path,
    pin::Pin,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Mutex,
    },
    time::Duration,
};

use super::*;
use crate::{change::ChangeShown, permission::ToolArea, start::MOST_WAITED};
use launcher_api::{
    ApiError, AppSession, Build, ContentCategory, ContentFile, ContentFileBatch, ContentFiles,
    ContentFingerprints, ContentKind, ContentProjectDetails, ContentProjects, ContentQuery,
    ContentSearch, ContentTarget, Pack, PackFiles,
};
use launcher_content::{KeyStore, KeyStoreError};
use launcher_core::config::Channel;
use launcher_game::{GameEnd, LauncherChange, PreferencesChange, StartState};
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

    async fn content_categories(&self, _: &ContentKind) -> Result<Vec<ContentCategory>, ApiError> {
        Err(ApiError::NoSession)
    }
}

struct Says {
    verdict: Verdict,
    asked: AtomicUsize,
    shown: Mutex<Option<ChangeShown>>,
    starts: Mutex<Option<String>>,
}

impl Player for Says {
    async fn asked(&self, asking: Asking) -> Verdict {
        self.asked.fetch_add(1, Ordering::Relaxed);
        *self.shown.lock().unwrap() = asking.change;
        *self.starts.lock().unwrap() = asking.starts;
        self.verdict
    }
}

/// A window that starts no game: what a start it is handed comes to is what the test set with `then`.
#[derive(Default)]
struct Plays {
    played: Mutex<Vec<InstanceId>>,
    then: Mutex<Option<StartState>>,
}

impl Window for Parts {
    fn play(&self, instance: &InstanceId) {
        self.window.played.lock().unwrap().push(instance.clone());
        if let Some(state) = self.window.then.lock().unwrap().take() {
            self.game.count_start(instance, state);
        }
    }
}

struct Parts {
    player: Says,
    window: Plays,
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
                shown: Mutex::new(None),
                starts: Mutex::new(None),
            },
            window: Plays::default(),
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
            window: self,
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

    async fn let_instances(&self, permission: Permission) {
        self.choose(PreferencesChange {
            ai_client_instances: Some(permission),
            ..PreferencesChange::default()
        })
        .await;
    }

    fn shown(&self) -> Option<ChangeShown> {
        self.player.shown.lock().unwrap().clone()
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
    let rules = |logs| AiClientRules {
        served: true,
        logs,
        instances: Permission::Ask,
    };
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
    for tool in ["game_log", "crash_report", "content_change", "game_start"] {
        let gone = json!({ "name": tool, "arguments": { "instance": "gone" } });
        let why = parts.failed(&gone.to_string()).await;
        assert_eq!(why, InstallError::UnknownInstance.to_string(), "{tool}");
    }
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

struct Held {
    parts: Parts,
    instance: launcher_install::Instance,
    _root: Scratch,
}

impl Held {
    /// A launcher with AI clients on and an instance that holds one mod, put there by hand.
    async fn with_a_mod(name: &str) -> Self {
        let root = Scratch::new(name);
        let parts = Parts::in_folder(&root);
        parts.turn_on().await;
        let instance = parts.instances.list().await.unwrap().remove(0);
        let mods = instance.folder().join("mods");
        std::fs::create_dir_all(&mods).unwrap();
        std::fs::write(mods.join("sodium.jar"), "jar").unwrap();
        Self {
            parts,
            instance,
            _root: root,
        }
    }

    fn change(&self, change: Value) -> String {
        let mut arguments = change;
        arguments["instance"] = json!(self.instance.id);
        json!({ "name": "content_change", "arguments": arguments }).to_string()
    }

    fn switch_off(&self) -> String {
        self.change(json!({ "switch_off": ["mods/sodium.jar"] }))
    }

    fn is_switched_off(&self) -> bool {
        let mods = self.instance.folder().join("mods");
        !mods.join("sodium.jar").exists() && mods.join("sodium.jar.disabled").exists()
    }
}

#[tokio::test]
async fn a_change_is_refused_where_the_window_refuses_it_and_before_the_player_is_asked() {
    let held = Held::with_a_mod("mcp-change-gates").await;
    let parts = &held.parts;

    let unmanaged = parts.failed(&held.switch_off()).await;
    assert_eq!(unmanaged, InstallError::ContentUnmanaged.to_string());

    parts.settings.manage_content(&held.instance).await;
    let running = parts.game.counted_as_running(&held.instance.id);
    let playing = parts.failed(&held.switch_off()).await;
    assert_eq!(playing, InstallError::GameRunning.to_string());
    drop(running);

    assert_eq!(parts.times_asked(), 0);
    assert!(!held.is_switched_off());
}

#[tokio::test]
async fn a_change_runs_only_once_the_player_allowed_the_plan_they_were_shown() {
    let mut held = Held::with_a_mod("mcp-change-asked").await;
    held.parts.settings.manage_content(&held.instance).await;

    let declined = held.parts.failed(&held.switch_off()).await;
    assert_eq!(declined, DECLINED);
    assert!(!held.is_switched_off());
    let shown = held.parts.shown().unwrap();
    assert_eq!(shown.instance, held.instance.name);
    assert_eq!(shown.switched_off.len(), 1);
    assert_eq!(shown.switched_off[0].file_name, "sodium.jar");
    assert!(shown.added.is_empty() && shown.switched_on.is_empty());

    held.parts.player.verdict = Verdict::Unanswered;
    assert_eq!(held.parts.failed(&held.switch_off()).await, UNANSWERED);
    assert!(!held.is_switched_off());

    held.parts.player.verdict = Verdict::Allowed;
    let Answer::Done(told) = held.parts.answered(&held.switch_off()).await else {
        panic!("the change is not made");
    };
    assert_eq!(told["changed"], true);
    assert_eq!(told["switched_off"], json!(["mods/sodium.jar"]));
    assert_eq!(told["failed"], json!([]));
    assert!(held.is_switched_off());
    assert_eq!(held.parts.times_asked(), 3);
}

#[tokio::test]
async fn a_change_is_withheld_while_off_and_runs_unasked_once_the_player_allows_the_area() {
    let held = Held::with_a_mod("mcp-change-rule").await;
    let parts = &held.parts;
    parts.settings.manage_content(&held.instance).await;

    parts.let_instances(Permission::Off).await;
    let off = parts.failed(&held.switch_off()).await;
    assert_eq!(off, ToolArea::Instances.turned_off());
    let withheld = parts.said(r#""tools""#).await.withheld.unwrap();
    assert!(withheld.contains(&"content_change".to_owned()));
    assert!(!held.is_switched_off());

    parts.let_instances(Permission::Allow).await;
    let Answer::Done(told) = parts.answered(&held.switch_off()).await else {
        panic!("the change is not made");
    };
    assert_eq!(told["switched_off"], json!(["mods/sodium.jar"]));
    assert!(held.is_switched_off());
    assert_eq!(parts.times_asked(), 0);
}

#[tokio::test]
async fn a_change_that_changes_nothing_or_names_what_is_not_there_asks_nobody() {
    let held = Held::with_a_mod("mcp-change-nothing").await;
    let parts = &held.parts;
    parts.settings.manage_content(&held.instance).await;

    let on_already = held.change(json!({ "switch_on": ["mods/sodium.jar"] }));
    let Answer::Done(told) = parts.answered(&on_already).await else {
        panic!("a file that is on already is no failure");
    };
    assert_eq!(told["changed"], false);
    assert_eq!(told["already_there"][0]["path"], "mods/sodium.jar");

    let empty = parts.failed(&held.change(json!({}))).await;
    assert_eq!(empty, "The call names no change.");
    let missing = held.change(json!({ "switch_off": ["mods/none.jar"] }));
    assert!(parts.failed(&missing).await.contains("mods/none.jar"));
    let stale = held.change(json!({ "update": ["mods/sodium.jar"] }));
    assert!(parts.failed(&stale).await.contains("no update on offer"));
    let many: Vec<String> = (0..=crate::change::MOST_CHANGES)
        .map(|at| format!("mods/{at}.jar"))
        .collect();
    let over = parts
        .failed(&held.change(json!({ "switch_off": many })))
        .await;
    assert!(over.contains("51"), "{over}");

    assert_eq!(parts.times_asked(), 0);
    assert!(!held.is_switched_off());
}

// The thread that answers a question has 16 MiB. A megabyte here leaves room for the real app and the shell around it, whose futures are larger than this bench's.
#[test]
fn a_change_is_answered_within_a_megabyte_of_stack() {
    let answered = std::thread::Builder::new()
        .stack_size(1024 * 1024)
        .spawn(|| {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            runtime.block_on(async {
                let held = Held::with_a_mod("mcp-change-stack").await;
                held.parts.settings.manage_content(&held.instance).await;
                held.parts.let_instances(Permission::Allow).await;
                let missing = held.change(json!({ "update": ["mods/none.jar"] }));
                held.parts.failed(&missing).await;
                held.parts.answered(&held.switch_off()).await
            })
        })
        .unwrap()
        .join()
        .unwrap();
    assert!(matches!(answered, Answer::Done(_)));
}

struct Started {
    parts: Parts,
    instance: launcher_install::Instance,
    root: Scratch,
}

impl Started {
    /// A launcher with AI clients on, a player who allows what they are asked, and one instance.
    async fn allowed(name: &str) -> Self {
        let root = Scratch::new(name);
        let mut parts = Parts::in_folder(&root);
        parts.turn_on().await;
        parts.player.verdict = Verdict::Allowed;
        let instance = parts.instances.list().await.unwrap().remove(0);
        Self {
            parts,
            instance,
            root,
        }
    }

    fn call(&self, tool: &str, more: Value) -> String {
        let mut arguments = more;
        arguments["instance"] = json!(self.instance.id);
        json!({ "name": tool, "arguments": arguments }).to_string()
    }

    fn start(&self) -> String {
        self.call("game_start", json!({}))
    }

    fn then(&self, state: StartState) {
        *self.parts.window.then.lock().unwrap() = Some(state);
    }

    fn times_played(&self) -> usize {
        self.parts.window.played.lock().unwrap().len()
    }
}

#[tokio::test(start_paused = true)]
async fn a_game_is_started_only_once_the_player_allowed_that_start_whatever_the_area_allows() {
    let mut started = Started::allowed("mcp-start-asked").await;

    started.parts.let_instances(Permission::Off).await;
    let off = started.parts.failed(&started.start()).await;
    assert_eq!(off, ToolArea::Instances.turned_off());
    let withheld = started.parts.said(r#""tools""#).await.withheld.unwrap();
    assert!(withheld.contains(&"game_start".to_owned()));
    assert!(!withheld.contains(&"game_status".to_owned()));
    assert_eq!(started.parts.times_asked(), 0);

    started.parts.let_instances(Permission::Allow).await;
    started.parts.player.verdict = Verdict::Declined;
    assert_eq!(started.parts.failed(&started.start()).await, DECLINED);
    started.parts.player.verdict = Verdict::Unanswered;
    assert_eq!(started.parts.failed(&started.start()).await, UNANSWERED);
    assert_eq!(started.parts.times_asked(), 2);
    assert_eq!(started.times_played(), 0);
    let named = started.parts.player.starts.lock().unwrap().clone();
    assert_eq!(named, Some(started.instance.name.clone()));

    started.parts.player.verdict = Verdict::Allowed;
    started.then(StartState::Running);
    let Answer::Done(told) = started.parts.answered(&started.start()).await else {
        panic!("the game is not started");
    };
    assert_eq!(started.parts.times_asked(), 3);
    let played = started.parts.window.played.lock().unwrap().clone();
    assert_eq!(played, [started.instance.id.clone()]);
    assert_eq!(told["last_start"]["state"], "running");
    assert!(told["last_start"].get("why").is_none());
}

#[tokio::test(start_paused = true)]
async fn a_start_answers_why_the_game_was_not_started_and_how_one_that_ended_at_once_did() {
    let started = Started::allowed("mcp-start-failed").await;

    started.then(StartState::NotStarted {
        why: "Could not start the game.".to_owned(),
    });
    let unstarted = started.parts.failed(&started.start()).await;
    assert_eq!(
        unstarted,
        "The game was not started: Could not start the game."
    );

    let unanswered = started.parts.failed(&started.start()).await;
    assert!(
        unanswered.contains("has not started the game"),
        "{unanswered}"
    );
    assert_eq!(started.times_played(), 2);

    started.then(StartState::Ended {
        at: seconds_now(),
        end: GameEnd::Crashed {
            code: Some(1),
            cause: None,
        },
    });
    let Answer::Done(told) = started.parts.answered(&started.start()).await else {
        panic!("a game that ended at once is no failure of the call");
    };
    assert_eq!(told["running"], false);
    assert_eq!(told["last_start"]["state"], "crashed");
    assert_eq!(told["last_start"]["exit_code"], 1);
}

#[tokio::test(start_paused = true)]
async fn no_start_is_asked_for_while_a_game_runs() {
    let started = Started::allowed("mcp-start-running").await;
    let other: InstanceId = "another-instance".parse().unwrap();

    let running = started.parts.game.counted_as_running(&started.instance.id);
    let own = started.parts.failed(&started.start()).await;
    assert!(own.contains("already runs"), "{own}");
    drop(running);

    let running = started.parts.game.counted_as_running(&other);
    let another = started.parts.failed(&started.start()).await;
    assert!(another.contains("another instance"), "{another}");
    drop(running);

    assert_eq!(started.parts.times_asked(), 0);
    assert_eq!(started.times_played(), 0);
}

#[tokio::test(start_paused = true)]
async fn the_status_of_a_game_waits_for_its_end_as_long_as_asked_and_no_longer() {
    let started = Started::allowed("mcp-status").await;
    let parts = &started.parts;
    let id = &started.instance.id;
    let status = started.call("game_status", json!({}));
    let waiting = started.call("game_status", json!({ "wait_seconds": 100_000 }));

    let Answer::Done(never) = parts.answered(&status).await else {
        panic!("the status is not told");
    };
    assert_eq!(never, json!({ "running": false }));

    let running = parts.game.counted_as_running(id);
    parts.game.count_start(id, StartState::Running);
    let asked = tokio::time::Instant::now();
    let Answer::Done(at_once) = parts.answered(&status).await else {
        panic!("the status is not told");
    };
    assert_eq!(at_once["running"], true);
    assert_eq!(at_once["last_start"]["state"], "running");
    assert!(asked.elapsed() < Duration::from_secs(1));

    let Answer::Done(still) = parts.answered(&waiting).await else {
        panic!("the status is not told");
    };
    assert_eq!(still["running"], true);
    let waited = asked.elapsed().as_secs();
    assert!((MOST_WAITED..MOST_WAITED + 2).contains(&waited), "{waited}");

    let ending = async {
        tokio::time::sleep(Duration::from_secs(20)).await;
        drop(running);
    };
    let asked = tokio::time::Instant::now();
    let (ended, ()) = tokio::join!(parts.answered(&waiting), ending);
    let Answer::Done(ended) = ended else {
        panic!("the status is not told");
    };
    assert_eq!(ended["running"], false);
    assert!(asked.elapsed() < Duration::from_secs(22));

    parts.let_logs(Permission::Allow).await;
    let logs = started.root.join("logs");
    std::fs::create_dir_all(&logs).unwrap();
    let name = started.instance.folder_name();
    for run in ["log", "previous.log"] {
        std::fs::write(logs.join(format!("game-{name}.{run}")), "started\n").unwrap();
    }
    let log = started.call("game_log", json!({}));
    let Answer::Done(last) = parts.answered(&log).await else {
        panic!("the log is not told");
    };
    assert_eq!(last["last_start"]["state"], "running");
    let log = started.call("game_log", json!({ "run": "previous" }));
    let Answer::Done(previous) = parts.answered(&log).await else {
        panic!("the log is not told");
    };
    assert_eq!(previous["running"], false);
    assert!(previous.get("last_start").is_none());
}
