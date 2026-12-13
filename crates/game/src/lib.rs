mod backups;
mod changes;
mod crash;
mod crash_reports;
mod error;
mod game;
mod game_window;
mod hooks;
mod java;
mod jvm;
mod jvm_settings;
mod log_lines;
mod logs;
mod mask;
mod memory;
mod notices;
mod overridable;
mod overrides;
mod preferences;
mod process;
mod process_tree;
mod run_note;
mod settings;
mod share;
mod sources;
mod stored;
mod target;
mod texts;
mod ui_log;
mod window;

pub use backups::{AutoBackupSettings, AutoBackups, BackupsKept, BackupsKeptSetting, BackupsMade};
pub use changes::{InstanceOptions, LauncherChange, LauncherValues, OptionsChange};
pub use crash::CrashCause;
pub use crash_reports::{crash_report_lines, crash_reports, CrashReport};
pub use error::{GameError, GameFailure, GameFailureKind, SettingsError};
pub use game::{Around, FoundRun, Game, GameEnd, GameExit, LastStart, Player, Run, StartState};
pub use game_window::{
    AfterGame, AfterWork, DuringGame, GameWindowSettings, OnClose, RunOver, WhilePlaying,
    WindowSize, WindowSizeRefused,
};
pub use hooks::{Hook, HookFailure, HookRefused, HookSettings, LauncherHooks};
pub use java::{JavaInfo, JavaProblem};
pub use jvm::{EnvironmentRefused, FlagRefused};
pub use jvm_settings::{JavaSetting, JvmContext, JvmSettings, LauncherJvm, OtherJava};
pub use log_lines::{LinesAsked, LinesFrom, LogFile, LogLines, LINES_MOST_LETTERS};
pub use logs::{game_logs_folder, LogsUsage};
pub use mask::Mask;
pub use memory::MemorySettings;
pub use notices::{LauncherUpdates, Notice, Notifications};
pub use overridable::{Choice, Own};
pub use overrides::{Overrides, PickedJava};
pub use preferences::{
    InterfaceScale, InterfaceScaleSetting, Language, Opening, Permission, Preferences,
    PreferencesChange, ReduceMotion, StartPage, Theme,
};
pub use settings::{AiClientRules, Playtime, Settings, StartSettings, WindowSettings};
pub use share::{LogShare, ShareError};
pub use sources::{ContentSite, SitesHidden};
pub use stored::{LastView, ParallelDownloadsSetting};
pub use target::{Target, TargetRefused};
pub use texts::TextsChange;
pub use ui_log::{UiLevel, UiReport, UiSource};

#[cfg(test)]
pub(crate) mod testing {
    use std::{
        path::{Path, PathBuf},
        sync::{Arc, Mutex, PoisonError},
    };

    use launcher_core::config::Channel;
    use launcher_install::{Instance, Instances, LaunchProfile};
    pub(crate) use launcher_testing::instance_in;

    use crate::{Game, JavaInfo, Settings};

    static LOGGED: Mutex<Vec<String>> = Mutex::new(Vec::new());

    struct Kept;

    impl log::Log for Kept {
        fn enabled(&self, _: &log::Metadata<'_>) -> bool {
            true
        }

        fn log(&self, record: &log::Record<'_>) {
            let mut logged = LOGGED.lock().unwrap_or_else(PoisonError::into_inner);
            logged.push(record.args().to_string());
        }

        fn flush(&self) {}
    }

    /// Keeps every line the tests of this crate log from here on, for `logged`.
    pub(crate) fn keep_log() {
        if log::set_logger(&Kept).is_ok() {
            log::set_max_level(log::LevelFilter::Trace);
        }
    }

    /// The lines logged since `keep_log`, those of every test that ran meanwhile: look for a text only one test writes.
    pub(crate) fn logged() -> Vec<String> {
        LOGGED
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub(crate) fn settings_in(dir: &Path) -> Settings {
        Settings::new(dir.join("settings.json"))
    }

    pub(crate) fn game_in(dir: &Path) -> Game {
        Game::new(Arc::new(settings_in(dir)), dir.join("logs"))
    }

    pub(crate) fn has_part_files(dir: &Path) -> bool {
        walkdir(dir).any(|path| {
            path.extension()
                .is_some_and(|extension| extension == "part")
        })
    }

    fn walkdir(dir: &Path) -> Box<dyn Iterator<Item = PathBuf>> {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return Box::new(std::iter::empty());
        };
        Box::new(entries.flatten().flat_map(|entry| {
            let path = entry.path();
            if path.is_dir() {
                walkdir(&path)
            } else {
                Box::new(std::iter::once(path))
            }
        }))
    }

    pub(crate) async fn other_instance_in(dir: &Path) -> Instance {
        let instances = Instances::new(dir, Channel::Staging);
        instances.list().await.unwrap().remove(0)
    }

    #[cfg(windows)]
    const HOOK_SCRIPT: (&str, &str) = (
        "hook.cmd",
        "@echo off\r\necho hook ran in %CD% for %INST_NAME%\r\nif \"%~1\"==\"fail\" (echo something went wrong 1>&2 & exit /b 7)\r\nif \"%~1\"==\"sleep\" ping -n 10 127.0.0.1 >nul\r\nif \"%~1\"==\"linger\" start /b ping -n 10 127.0.0.1\r\nif \"%~1\"==\"touch\" type nul > \"%~2\"\r\nexit /b 0\r\n",
    );
    #[cfg(not(windows))]
    const HOOK_SCRIPT: (&str, &str) = (
        "hook.sh",
        "#!/bin/sh\necho \"hook ran in $PWD for $INST_NAME\"\nif [ \"$1\" = fail ]; then echo something went wrong >&2; exit 7; fi\nif [ \"$1\" = sleep ]; then sleep 10; fi\nif [ \"$1\" = linger ]; then sleep 10 & fi\nif [ \"$1\" = touch ]; then : > \"$2\"; fi\nexit 0\n",
    );
    #[cfg(windows)]
    const WRAPPER_SCRIPT: (&str, &str) = (
        "wrap.cmd",
        "@echo off\r\necho wrapped for %INST_NAME%\r\ncmd /s /c \"%*\"\r\nexit /b %errorlevel%\r\n",
    );
    #[cfg(not(windows))]
    const WRAPPER_SCRIPT: (&str, &str) = (
        "wrap.sh",
        "#!/bin/sh\necho \"wrapped for $INST_NAME\"\n\"$@\"\nexit $?\n",
    );

    #[cfg(windows)]
    const FAKE_JAVA: (&str, &str) = (
        "java.cmd",
        "@echo off\r\nif \"%~1\"==\"-version\" (echo openjdk version \"JAVA_VERSION\" 1>&2 & exit /b 0)\r\necho game output\r\necho %* | findstr /C:\"sleeper\" >nul && (ping -n 3 127.0.0.1 >nul & echo awake)\r\necho %* | findstr /C:\"crasher\" >nul && exit /b 3\r\necho %* | findstr /C:\"hungry\" >nul && echo java.lang.OutOfMemoryError: Java heap space&& exit /b 1\r\nexit /b 0\r\n",
    );
    #[cfg(not(windows))]
    const FAKE_JAVA: (&str, &str) = (
        "java.sh",
        "#!/bin/sh\nif [ \"$1\" = -version ]; then echo 'openjdk version \"JAVA_VERSION\"' >&2; exit 0; fi\necho game output\ncase \"$*\" in *sleeper*) sleep 2; echo awake;; esac\ncase \"$*\" in *crasher*) exit 3;; esac\ncase \"$*\" in *hungry*) echo \"java.lang.OutOfMemoryError: Java heap space\"; exit 1;; esac\nexit 0\n",
    );
    const FAKE_JAVA_VERSION: &str = "JAVA_VERSION";

    /// A script in a folder of its own under `dir` that answers `-version` as the Java `version` does and else plays the game: it prints, sleeps for a player named `sleeper`, ends with code 3 for `crasher` and out of memory for `hungry`. Answers with its path.
    pub(crate) fn fake_java(dir: &Path, version: &str) -> PathBuf {
        let folder = dir.join(format!("java-{version}"));
        std::fs::create_dir_all(&folder).unwrap();
        let (name, text) = FAKE_JAVA;
        let text = text.replace(FAKE_JAVA_VERSION, version);
        PathBuf::from(script(&folder, (name, &text)))
    }

    /// What the `fake_java` at `java` answers when it is asked what Java it is.
    pub(crate) fn fake_java_info(java: &Path, version: &str, major: u32) -> JavaInfo {
        JavaInfo {
            path: java.to_string_lossy().into_owned(),
            version: version.to_owned(),
            major,
            vendor: None,
        }
    }

    /// The profile of a game that asks for the Java `java_major` and has nothing else to it.
    pub(crate) fn profile_asking_for(java_major: u32) -> LaunchProfile {
        LaunchProfile {
            java: PathBuf::from("java"),
            java_major,
            main_class: "net.minecraft.client.main.Main".into(),
            jvm_arguments: Vec::new(),
            game_arguments: Vec::new(),
            feature_arguments: Default::default(),
            values: Default::default(),
            natives_dir: PathBuf::from("natives"),
        }
    }

    /// A script in `dir` that prints where it ran, fails with `fail`, waits with `sleep`, leaves a process behind with `linger` and creates its second argument with `touch`. Answers with its path.
    pub(crate) fn hook_script(dir: &Path) -> String {
        script(dir, HOOK_SCRIPT)
    }

    /// A script in `dir` that says it ran, starts its arguments as a process of their own and waits for it. Answers with its path.
    pub(crate) fn wrapper_script(dir: &Path) -> String {
        script(dir, WRAPPER_SCRIPT)
    }

    fn script(dir: &Path, (name, text): (&str, &str)) -> String {
        let path = dir.join(name);
        std::fs::write(&path, text).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        path.to_string_lossy().into_owned()
    }
}
