use std::{
    collections::{BTreeMap, HashMap},
    path::Path,
};

use launcher_core::time::seconds_now;
use launcher_install::{InstallError, Instance, LaunchProfile};
use launcher_saves::{Saves, WorldsBefore};
use launcher_testing::Scratch;

use super::{
    command_line::{arguments, java_args, substitute},
    *,
};
use crate::{
    changes::{LauncherChange, OptionsChange},
    error::{GameError, SettingsError},
    game_window::{GameWindow, WindowSize},
    hooks::Hook,
    java::JavaProblem,
    jvm_settings::{JavaSetting, JvmContext},
    log_lines::{LinesAsked, LinesFrom},
    mask::Mask,
    overridable::Choice,
    stored::LastView,
    target::Target,
    testing::{
        fake_java, fake_java_info, game_in, has_part_files, hook_script, instance_in, keep_log,
        logged, other_instance_in, wrapper_script,
    },
    texts::TextsChange,
};

const TOKEN: &str = "secret-token";

fn server(address: &str) -> Target {
    Target::Server {
        address: address.to_owned(),
    }
}

fn world(folder: &str) -> Target {
    Target::World {
        folder: folder.to_owned(),
    }
}
const NO_CONTEXT: JvmContext<'static> = JvmContext {
    profile: None,
    others: &[],
};

fn profile(java: PathBuf, natives_dir: PathBuf) -> LaunchProfile {
    LaunchProfile {
        java,
        java_major: 21,
        main_class: "net.minecraft.client.main.Main".into(),
        jvm_arguments: vec![
            "-Djava.library.path=${natives_directory}".into(),
            "-Dminecraft.launcher.brand=${launcher_name}".into(),
            "-cp".into(),
            "${classpath}".into(),
        ],
        game_arguments: vec![
            "--username".into(),
            "${auth_player_name}".into(),
            "--version".into(),
            "${version_name}".into(),
            "--gameDir".into(),
            "${game_directory}".into(),
            "--uuid".into(),
            "${auth_uuid}".into(),
            "--accessToken".into(),
            "${auth_access_token}".into(),
            "--clientId".into(),
            "${clientid}".into(),
            "--userType".into(),
            "${user_type}".into(),
            "--quickPlayPath".into(),
            "${quickPlayPath}".into(),
        ],
        feature_arguments: BTreeMap::from([(
            "is_quick_play_multiplayer".to_owned(),
            vec![
                "--quickPlayMultiplayer".to_owned(),
                "${quickPlayMultiplayer}".to_owned(),
            ],
        )]),
        values: BTreeMap::from([
            ("version_name", "1.21.1".to_owned()),
            ("natives_directory", "natives".to_owned()),
            ("classpath", "lwjgl.jar;client.jar".to_owned()),
        ]),
        natives_dir,
    }
}

fn player(name: &str) -> Player {
    Player {
        name: name.into(),
        uuid: "069a79f444e94726a5befca90e38aaf5".into(),
        access_token: TOKEN.into(),
    }
}

const LOG: &str = "game-Createrington.log";
const PREVIOUS_LOG: &str = "game-Createrington.previous.log";

async fn game(test: &str) -> (Game, Instance, LaunchProfile, Scratch) {
    let dir = Scratch::new(test);
    let game = game_in(&dir);
    let instance = instance_in(&dir).await;
    let profile = profile(fake_java(&dir, "21.0.8"), dir.join("natives"));
    (game, instance, profile, dir)
}

const OTHER_LOG: &str = "game-Createrington (2).log";

async fn set_launcher_memory(game: &Game, memory_mb: u64) -> Result<(), SettingsError> {
    game.settings
        .save_launcher_settings(LauncherChange {
            memory_mb: Some(memory_mb),
            ..LauncherChange::default()
        })
        .await
        .map(|_| ())
}

#[test]
fn command_line_fills_every_placeholder_it_knows() {
    let profile = profile(PathBuf::from("java"), PathBuf::from("natives"));
    let instance = Path::new("instances").join("staging");

    let flags = ["-XX:+UseZGC".to_owned(), "-Dfoo=bar".to_owned()];
    let arguments = arguments(
        &profile,
        &player("matej"),
        &instance,
        6144,
        &flags,
        None,
        &GameWindow::GAMES_OWN,
    );

    assert_eq!(
        arguments,
        [
            "-Djava.library.path=natives",
            "-Dminecraft.launcher.brand=createrington-launcher",
            "-cp",
            "lwjgl.jar;client.jar",
            "-Xmx6144M",
            "-XX:+UseZGC",
            "-Dfoo=bar",
            "net.minecraft.client.main.Main",
            "--username",
            "matej",
            "--version",
            "1.21.1",
            "--gameDir",
            &*instance.to_string_lossy(),
            "--uuid",
            "069a79f444e94726a5befca90e38aaf5",
            "--accessToken",
            TOKEN,
            "--clientId",
            "",
            "--userType",
            "msa",
            "--quickPlayPath",
            "${quickPlayPath}",
        ]
    );
}

#[test]
fn the_window_is_asked_for_after_the_games_own_arguments_with_the_size_filled_in() {
    let mut profile = profile(PathBuf::from("java"), PathBuf::from("natives"));
    profile.feature_arguments.insert(
        "has_custom_resolution".to_owned(),
        vec![
            "--width".to_owned(),
            "${resolution_width}".to_owned(),
            "--height".to_owned(),
            "${resolution_height}".to_owned(),
        ],
    );
    let instance = Path::new("instances").join("staging");
    let window = GameWindow {
        size: Some(WindowSize {
            width: 1280,
            height: 720,
        }),
        fullscreen: true,
    };

    let sized = arguments(
        &profile,
        &player("matej"),
        &instance,
        6144,
        &[],
        Some(&server("mc.createrington.com")),
        &window,
    );
    let games_own = arguments(
        &profile,
        &player("matej"),
        &instance,
        6144,
        &[],
        Some(&server("mc.createrington.com")),
        &GameWindow::GAMES_OWN,
    );

    assert_eq!(sized[..games_own.len()], games_own[..]);
    assert_eq!(
        sized[games_own.len()..],
        ["--width", "1280", "--height", "720", "--fullscreen"]
    );
}

#[test]
fn a_server_is_joined_through_the_quick_play_arguments_of_the_version() {
    let mut profile = profile(PathBuf::from("java"), PathBuf::from("natives"));
    let instance = Path::new("instances").join("staging");

    let joining = arguments(
        &profile,
        &player("matej"),
        &instance,
        6144,
        &[],
        Some(&server("mc.createrington.com")),
        &GameWindow::GAMES_OWN,
    );
    let title_screen = arguments(
        &profile,
        &player("matej"),
        &instance,
        6144,
        &[],
        None,
        &GameWindow::GAMES_OWN,
    );
    assert_eq!(
        joining[title_screen.len()..],
        ["--quickPlayMultiplayer", "mc.createrington.com"]
    );
    assert_eq!(joining[..title_screen.len()], title_screen[..]);

    profile.feature_arguments.clear();
    let too_old = arguments(
        &profile,
        &player("matej"),
        &instance,
        6144,
        &[],
        Some(&server("mc.createrington.com")),
        &GameWindow::GAMES_OWN,
    );
    assert_eq!(too_old, title_screen);
}

#[test]
fn a_world_is_opened_through_the_singleplayer_quick_play_arguments() {
    let mut profile = profile(PathBuf::from("java"), PathBuf::from("natives"));
    profile.feature_arguments.insert(
        "is_quick_play_singleplayer".to_owned(),
        vec![
            "--quickPlaySingleplayer".to_owned(),
            "${quickPlaySingleplayer}".to_owned(),
        ],
    );
    let instance = Path::new("instances").join("staging");

    let opening = arguments(
        &profile,
        &player("matej"),
        &instance,
        6144,
        &[],
        Some(&world("New World (1)")),
        &GameWindow::GAMES_OWN,
    );
    let title_screen = arguments(
        &profile,
        &player("matej"),
        &instance,
        6144,
        &[],
        None,
        &GameWindow::GAMES_OWN,
    );
    assert_eq!(
        opening[title_screen.len()..],
        ["--quickPlaySingleplayer", "New World (1)"]
    );
    assert_eq!(world("New World").to_string(), "in the world New World");
    assert_eq!(
        server("mc.createrington.com").to_string(),
        "on mc.createrington.com"
    );
}

#[test]
fn placeholders_are_filled_wherever_they_stand() {
    let values = HashMap::from([("a", "1"), ("b", "2")]);
    assert_eq!(substitute("${a}", &values), "1");
    assert_eq!(substitute("x=${a}:${b}:${c}!", &values), "x=1:2:${c}!");
    assert_eq!(substitute("no placeholder", &values), "no placeholder");
    assert_eq!(substitute("open ${a", &values), "open ${a");
    assert_eq!(substitute("", &values), "");
}

#[test]
fn exit_serialises_for_the_ui() {
    let crashed = GameExit {
        end: GameEnd::Crashed {
            code: Some(1),
            cause: Some(CrashCause::OutOfMemory),
        },
        post_exit: None,
        backups: None,
    };
    assert!(crashed.has_crashed());
    assert_eq!(
        serde_json::to_value(crashed).unwrap(),
        serde_json::json!({
            "end": { "kind": "crashed", "code": 1, "cause": { "kind": "out-of-memory" } },
            "postExit": null,
            "backups": null
        })
    );
    let stopped = GameExit::stopped_early();
    assert!(!stopped.has_crashed());
    assert_eq!(
        serde_json::to_value(stopped).unwrap()["end"],
        serde_json::json!({ "kind": "stopped" })
    );
}

#[test]
fn token_is_not_printed_with_the_player() {
    let printed = format!("{:?}", player("matej"));
    assert!(printed.contains("matej"));
    assert!(!printed.contains(TOKEN));
}

#[tokio::test]
async fn game_that_closes_normally_did_not_crash_and_left_its_output() {
    let (game, instance, profile, dir) = game("play-ok").await;
    assert_eq!(game.settings.last_played(&instance).await, None);
    let before = seconds_now();

    let exit = game
        .play(&instance, &profile, player("matej"), None, || {})
        .await
        .unwrap();

    assert_eq!(
        exit,
        GameExit {
            end: GameEnd::Closed,
            post_exit: None,
            backups: None,
        }
    );
    assert!(!game.is_running(&instance.id));
    assert!(dir.join("natives").is_dir());
    let log = std::fs::read_to_string(dir.join("logs").join(LOG)).unwrap();
    assert!(log.starts_with("Starting Minecraft 1.21.1 for matej with "));
    assert!(log.contains("game output"));
    assert!(!log.contains(TOKEN));
    let played = game.settings.last_played(&instance).await.unwrap();
    assert!(played >= before && played <= seconds_now());
    let other = other_instance_in(&dir).await;
    assert_eq!(game.settings.last_played(&other).await, None);
}

#[tokio::test]
async fn the_first_line_of_the_log_says_what_the_game_started_with() {
    let (game, instance, profile, dir) = game("play-headline").await;
    set_launcher_memory(&game, 2048).await.unwrap();
    let java = profile.java.display();
    let first_line = || {
        let log = std::fs::read_to_string(dir.join("logs").join(LOG)).unwrap();
        log.lines().next().unwrap().to_owned()
    };

    game.play(&instance, &profile, player("matej"), None, || {})
        .await
        .unwrap();
    assert_eq!(
        first_line(),
        format!("Starting Minecraft 1.21.1 for matej with 2048 MB using {java}")
    );

    game.settings
        .save_options(
            &instance,
            NO_CONTEXT,
            OptionsChange {
                fullscreen: Some(Choice::Custom { value: true }),
                ..OptionsChange::default()
            },
        )
        .await
        .unwrap();
    let server = server("mc.createrington.com");
    game.play(&instance, &profile, player("matej"), Some(&server), || {})
        .await
        .unwrap();
    assert_eq!(
        first_line(),
        format!(
            "Starting Minecraft 1.21.1 for matej with 2048 MB on mc.createrington.com in fullscreen using {java}"
        )
    );
}

#[tokio::test]
async fn game_that_ends_with_an_error_code_crashed() {
    let (game, instance, profile, _dir) = game("play-crash").await;

    let exit = game
        .play(&instance, &profile, player("crasher"), None, || {})
        .await
        .unwrap();

    assert_eq!(
        exit,
        GameExit {
            end: GameEnd::Crashed {
                code: Some(3),
                cause: None,
            },
            post_exit: None,
            backups: None,
        }
    );
}

#[tokio::test]
async fn game_that_ran_out_of_memory_crashed_with_that_cause() {
    let (game, instance, profile, _dir) = game("play-out-of-memory").await;

    let exit = game
        .play(&instance, &profile, player("hungry"), None, || {})
        .await
        .unwrap();

    assert_eq!(
        exit,
        GameExit {
            end: GameEnd::Crashed {
                code: Some(1),
                cause: Some(CrashCause::OutOfMemory),
            },
            post_exit: None,
            backups: None,
        }
    );
}

#[tokio::test]
async fn output_of_the_run_before_is_kept() {
    let (game, instance, profile, dir) = game("play-logs").await;

    game.play(&instance, &profile, player("first"), None, || {})
        .await
        .unwrap();
    game.play(&instance, &profile, player("second"), None, || {})
        .await
        .unwrap();

    let read = |name: &str| std::fs::read_to_string(dir.join("logs").join(name)).unwrap();
    assert!(read(LOG).contains("for second with"));
    assert!(read(PREVIOUS_LOG).contains("for first with"));
}

#[tokio::test]
async fn game_starts_even_when_its_log_cannot_be_written() {
    let dir = Scratch::new("play-no-log");
    std::fs::write(dir.join("logs"), b"a file where the folder should be").unwrap();
    let game = game_in(&dir);
    let instance = instance_in(&dir).await;
    let profile = profile(fake_java(&dir, "21.0.8"), dir.join("natives"));

    let exit = game
        .play(&instance, &profile, player("matej"), None, || {})
        .await
        .unwrap();

    assert_eq!(exit.end, GameEnd::Closed);
}

#[tokio::test]
async fn every_instance_has_its_own_log_and_takes_it_along_when_it_goes() {
    let (game, instance, profile, dir) = game("play-two-logs").await;
    let other = other_instance_in(&dir).await;
    let logs = dir.join("logs");

    for name in ["first", "again"] {
        game.play(&instance, &profile, player(name), None, || {})
            .await
            .unwrap();
    }
    game.play(&other, &profile, player("second"), None, || {})
        .await
        .unwrap();

    let read = |name: &str| std::fs::read_to_string(logs.join(name)).unwrap();
    assert!(read(LOG).contains("for again with"));
    assert!(read(PREVIOUS_LOG).contains("for first with"));
    assert!(read(OTHER_LOG).contains("for second with"));

    game.remove_logs(&instance).await;

    assert!(!logs.join(LOG).exists());
    assert!(!logs.join(PREVIOUS_LOG).exists());
    assert!(read(OTHER_LOG).contains("for second with"));
    game.remove_logs(&instance).await;
}

#[cfg(windows)]
#[tokio::test]
async fn log_of_the_run_before_held_open_does_not_stop_the_game() {
    use std::os::windows::fs::OpenOptionsExt;

    let (game, instance, profile, dir) = game("play-held-log").await;
    game.play(&instance, &profile, player("first"), None, || {})
        .await
        .unwrap();
    game.play(&instance, &profile, player("second"), None, || {})
        .await
        .unwrap();
    let previous = dir.join("logs").join(PREVIOUS_LOG);
    let held = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&previous)
        .unwrap();

    let exit = game
        .play(&instance, &profile, player("third"), None, || {})
        .await
        .unwrap();

    assert_eq!(exit.end, GameEnd::Closed);
    drop(held);
    let read = |name: &str| std::fs::read_to_string(dir.join("logs").join(name)).unwrap();
    assert!(read(LOG).contains("for third with"));
    assert!(read(PREVIOUS_LOG).contains("for first with"));
}

#[tokio::test]
async fn one_game_runs_at_a_time_and_it_is_the_game_of_its_instance() {
    let (game, instance, profile, dir) = game("play-twice").await;
    let other = other_instance_in(&dir).await;
    let game = std::sync::Arc::new(game);
    assert!(!game.is_running(&instance.id));
    assert!(!game.is_any_running());
    let mut changes = game.running_changes();
    assert_eq!(*changes.borrow_and_update(), None);

    let first = tokio::spawn({
        let (game, instance, profile) = (game.clone(), instance.clone(), profile.clone());
        async move {
            game.play(&instance, &profile, player("sleeper"), None, || {})
                .await
        }
    });
    let started = async {
        while !game.is_running(&instance.id) {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(10), started)
        .await
        .unwrap();
    assert!(!game.is_running(&other.id));
    assert!(game.is_any_running());
    assert!(changes.has_changed().unwrap());
    assert_eq!(*changes.borrow_and_update(), Some(instance.id.clone()));

    for refused in [&instance, &other] {
        let second = game
            .play(refused, &profile, player("matej"), None, || {})
            .await;
        assert!(matches!(second, Err(GameError::AlreadyRunning)));
    }
    assert!(game.is_running(&instance.id));
    assert!(!changes.has_changed().unwrap());

    assert_eq!(first.await.unwrap().unwrap().end, GameEnd::Closed);
    assert!(!game.is_running(&instance.id));
    assert!(!game.is_any_running());
    assert!(changes.has_changed().unwrap());
    assert_eq!(*changes.borrow_and_update(), None);
    let exit = game
        .play(&other, &profile, player("matej"), None, || {})
        .await;
    assert_eq!(exit.unwrap().end, GameEnd::Closed);
}

#[tokio::test]
async fn game_stopped_by_the_player_ends_and_did_not_crash() {
    let (game, instance, profile, dir) = game("play-stop").await;
    let other = other_instance_in(&dir).await;
    let game = std::sync::Arc::new(game);
    assert!(!game.stop(&instance.id));

    let run = tokio::spawn({
        let (game, instance, profile) = (game.clone(), instance.clone(), profile.clone());
        async move {
            game.play(&instance, &profile, player("sleeper"), None, || {})
                .await
        }
    });
    let started = async {
        while !game.is_running(&instance.id) {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(10), started)
        .await
        .unwrap();
    assert!(!game.stop(&other.id));
    assert!(game.is_running(&instance.id));
    assert!(game.stop(&instance.id));

    let exit = tokio::time::timeout(Duration::from_secs(1), run)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(exit.end, GameEnd::Stopped);
    assert!(!game.is_any_running());
    assert!(!game.stop(&instance.id));

    let again = game
        .play(&instance, &profile, player("matej"), None, || {})
        .await
        .unwrap();
    assert_eq!(again.end, GameEnd::Closed);
}

#[tokio::test]
async fn game_starts_with_the_launchers_flags_and_variables_unless_the_instance_has_its_own() {
    let (game, instance, profile, dir) = game("play-launcher-jvm").await;
    let read_log = || std::fs::read_to_string(dir.join("logs").join(LOG)).unwrap();
    game.settings
        .save_launcher_settings(LauncherChange {
            texts: TextsChange {
                extra_flags: Some("-XX:+UseZGC".into()),
                extra_flags_on: Some(true),
                environment: Some("LAUNCHER_VAR=1".into()),
                environment_on: Some(true),
                ..TextsChange::default()
            },
            ..LauncherChange::default()
        })
        .await
        .unwrap();

    game.play(&instance, &profile, player("matej"), None, || {})
        .await
        .unwrap();
    let headline = read_log();
    assert!(headline.contains("flags: -XX:+UseZGC"), "{headline}");
    assert!(headline.contains("environment: LAUNCHER_VAR"), "{headline}");

    game.settings
        .save_options(
            &instance,
            JvmContext {
                profile: None,
                others: &[],
            },
            OptionsChange {
                texts: TextsChange {
                    extra_flags: Some("-Dfoo=bar".into()),
                    extra_flags_on: Some(true),
                    environment_on: Some(true),
                    ..TextsChange::default()
                },
                ..OptionsChange::default()
            },
        )
        .await
        .unwrap();
    game.play(&instance, &profile, player("matej"), None, || {})
        .await
        .unwrap();
    let headline = read_log();
    assert!(headline.contains("flags: -Dfoo=bar"), "{headline}");
    assert!(!headline.contains("UseZGC"), "{headline}");
    assert!(!headline.contains("environment:"), "{headline}");
}

#[tokio::test]
async fn a_java_picked_in_settings_that_cannot_start_the_game_yields_to_the_launchers_own() {
    let (game, instance, profile, dir) = game("play-launcher-java").await;
    let not_java = dir.join("not-java.txt");
    std::fs::write(&not_java, b"not a program").unwrap();
    let settings_file = dir.join("settings.json");
    std::fs::write(
        &settings_file,
        format!(
            r#"{{"javaPath":{}}}"#,
            serde_json::to_string(&not_java).unwrap()
        ),
    )
    .unwrap();

    let exit = game
        .play(&instance, &profile, player("matej"), None, || {})
        .await
        .unwrap();
    assert_eq!(exit.end, GameEnd::Closed);
    let headline = std::fs::read_to_string(dir.join("logs").join(LOG)).unwrap();
    assert!(
        headline.contains(&format!("using {}", profile.java.display())),
        "{headline}"
    );
    let shown = game
        .settings
        .jvm(
            &instance,
            JvmContext {
                profile: Some(&profile),
                others: &[],
            },
        )
        .await;
    match shown.java {
        JavaSetting::Launcher { problem, .. } => {
            let problem = problem.unwrap();
            assert!(
                problem.contains("instead of the one selected in Settings"),
                "{problem}"
            );
        }
        own => panic!("{own:?}"),
    }

    std::fs::write(
        instance.folder().join("launcher.json"),
        format!(
            r#"{{"javaPath":{}}}"#,
            serde_json::to_string(&not_java).unwrap()
        ),
    )
    .unwrap();
    let refused = game
        .play(&instance, &profile, player("matej"), None, || {})
        .await;
    assert!(
        matches!(
            refused,
            Err(GameError::Settings(SettingsError::JavaUnusable(
                JavaProblem::Unrunnable | JavaProblem::NotJava
            )))
        ),
        "{refused:?}"
    );
}

fn picked_java(path: &Path) -> Option<Choice<PathBuf>> {
    Some(Choice::Custom {
        value: path.to_owned(),
    })
}

#[tokio::test]
async fn the_java_picked_for_an_instance_starts_its_game_unless_it_is_too_old() {
    let (game, instance, mut profile, dir) = game("play-own-java").await;
    let picked = fake_java(&dir, "22.0.2");
    game.settings
        .save_options(
            &instance,
            NO_CONTEXT,
            OptionsChange {
                java: picked_java(&picked),
                ..OptionsChange::default()
            },
        )
        .await
        .unwrap();

    let exit = game
        .play(&instance, &profile, player("matej"), None, || {})
        .await
        .unwrap();
    assert_eq!(exit.end, GameEnd::Closed);
    let headline = std::fs::read_to_string(dir.join("logs").join(LOG)).unwrap();
    assert!(
        headline.contains(&format!("using Java 22.0.2 at {}", picked.display())),
        "{headline}"
    );

    profile.java_major = 25;
    let refused = game
        .play(&instance, &profile, player("matej"), None, || {})
        .await
        .unwrap_err();
    assert_eq!(
        refused.to_string(),
        "Java 22.0.2 is too old for this version of Minecraft, which needs Java 25. Select another in Options."
    );
    let too_old = JavaProblem::TooOld {
        java: fake_java_info(&picked, "22.0.2", 22),
        needed: 25,
    };
    assert!(
        matches!(
            &refused,
            GameError::Settings(SettingsError::JavaUnusable(problem)) if *problem == too_old
        ),
        "{refused:?}"
    );
    assert!(!game.is_any_running());
}

#[tokio::test]
async fn the_java_picked_in_settings_starts_the_games_it_fits_and_the_launchers_own_the_others() {
    let (game, instance, mut profile, dir) = game("play-settings-java").await;
    let picked = fake_java(&dir, "22.0.2");
    let picked_info = fake_java_info(&picked, "22.0.2", 22);
    let stored = game
        .settings
        .save_launcher_settings(LauncherChange {
            java: picked_java(&picked),
            ..LauncherChange::default()
        })
        .await
        .unwrap();
    assert_eq!(
        stored.jvm.java,
        JavaSetting::Own {
            path: picked_info.path.clone(),
            java: Some(picked_info.clone()),
            problem: None,
        }
    );
    let read_log = || std::fs::read_to_string(dir.join("logs").join(LOG)).unwrap();

    game.play(&instance, &profile, player("matej"), None, || {})
        .await
        .unwrap();
    let headline = read_log();
    assert!(
        headline.contains(&format!("using Java 22.0.2 at {}", picked.display())),
        "{headline}"
    );
    let context = JvmContext {
        profile: Some(&profile),
        others: &[],
    };
    assert_eq!(
        game.settings.jvm(&instance, context).await.java,
        JavaSetting::Launcher {
            java: Some(picked_info),
            problem: None,
        }
    );

    profile.java_major = 25;
    game.play(&instance, &profile, player("matej"), None, || {})
        .await
        .unwrap();
    let headline = read_log();
    assert!(
        headline.contains(&format!("using {}", profile.java.display())),
        "{headline}"
    );
    let context = JvmContext {
        profile: Some(&profile),
        others: &[],
    };
    assert_eq!(
        game.settings.jvm(&instance, context).await.java,
        JavaSetting::Launcher {
            java: Some(fake_java_info(&profile.java, "21.0.8", 21)),
            problem: Some(
                "Java 22.0.2 is too old for this version of Minecraft, which needs Java 25. The launcher's own Java starts the game instead of the one selected in Settings."
                    .to_owned()
            ),
        }
    );
}

#[tokio::test]
async fn java_that_is_missing_is_reported() {
    let (game, instance, mut profile, dir) = game("play-missing").await;
    profile.java = dir.join("no-such-java");

    let result = game
        .play(&instance, &profile, player("matej"), None, || {})
        .await;

    assert!(matches!(result, Err(GameError::Start(_))));
    assert!(!game.is_running(&instance.id));
}

#[tokio::test]
async fn a_game_that_is_not_allowed_is_asked_about_while_it_counts_as_running() {
    let (game, instance, profile, dir) = game("play-not-allowed").await;

    let result = game
        .play_when(
            &instance,
            &profile,
            player("matej"),
            None,
            || {
                assert!(game.is_running(&instance.id));
                Err(GameError::from(InstallError::Repairing))
            },
            || {},
            Around {
                before: || async { WorldsBefore::default() },
                after: |_, _| async { None },
            },
        )
        .await;

    assert!(matches!(
        result,
        Err(GameError::Install(InstallError::Repairing))
    ));
    assert!(!game.is_any_running());
    assert!(!dir.join("logs").join(LOG).exists());
}

#[tokio::test]
async fn a_start_is_noted_next_to_the_settings_the_player_chose() {
    let (game, instance, profile, _dir) = game("play-noted-keeps-settings").await;
    let instance_file = instance.folder().join("launcher.json");
    std::fs::write(
        &instance_file,
        br#"{"format":1,"customMemoryMb":3072,"contentManagement":true}"#,
    )
    .unwrap();

    game.play(&instance, &profile, player("matej"), None, || {})
        .await
        .unwrap();

    let stored: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&instance_file).unwrap()).unwrap();
    assert_eq!(stored["customMemoryMb"], 3072);
    assert_eq!(stored["contentManagement"], true);
    assert!(stored["lastPlayedAt"].is_u64());
}

#[tokio::test]
async fn a_start_leaves_settings_it_cannot_read_as_they_are() {
    let (game, instance, profile, _dir) = game("play-noted-unreadable").await;
    let instance_file = instance.folder().join("launcher.json");
    let broken = br#"{"customMemoryMb":3072,"#;
    std::fs::write(&instance_file, broken).unwrap();

    game.play(&instance, &profile, player("matej"), None, || {})
        .await
        .unwrap();

    assert_eq!(std::fs::read(&instance_file).unwrap(), broken);
    assert_eq!(game.settings.last_played(&instance).await, None);
}

#[tokio::test]
async fn a_start_leaves_launcher_settings_it_cannot_read_as_they_are() {
    let (game, instance, profile, dir) = game("play-noted-launcher-unreadable").await;
    let launcher_file = dir.join("settings.json");
    std::fs::create_dir_all(&launcher_file).unwrap();

    game.play(&instance, &profile, player("matej"), None, || {})
        .await
        .unwrap();

    assert!(launcher_file.is_dir());
    assert!(game.settings.last_played(&instance).await.is_some());
    assert!(!has_part_files(&dir));
}

#[tokio::test]
async fn only_a_change_sets_launcher_settings_that_are_not_valid_aside() {
    let (game, instance, profile, dir) = game("read-invalid-launcher").await;
    let launcher_file = dir.join("settings.json");
    let set_aside = dir.join("settings.json.broken");
    let broken = br#"{"memoryMb":4096,"#;
    std::fs::write(&launcher_file, broken).unwrap();

    assert_eq!(game.settings.memory(&instance).await.custom_mb, None);
    assert!(!game.settings.content_management(&instance).await);
    assert_eq!(game.settings.playtime(&instance).await.played_seconds, 0);
    let _ = game.settings.auto_backups(&instance).await;
    assert_eq!(std::fs::read(&launcher_file).unwrap(), broken);
    assert!(!set_aside.exists());

    game.play(&instance, &profile, player("matej"), None, || {})
        .await
        .unwrap();
    assert!(game.settings.last_played(&instance).await.is_some());
    assert_eq!(std::fs::read(&launcher_file).unwrap(), broken);
    assert!(!set_aside.exists());

    let shown = LastView::Instance {
        id: instance.id.clone(),
    };
    let unstored = game.settings.set_last_view(shown.clone()).await;
    assert!(
        matches!(unstored, Err(SettingsError::Unreadable(_))),
        "{unstored:?}"
    );
    assert_eq!(std::fs::read(&launcher_file).unwrap(), broken);
    assert!(!set_aside.exists());

    set_launcher_memory(&game, 2048).await.unwrap();
    assert_eq!(std::fs::read(&set_aside).unwrap(), broken);
    assert_eq!(game.settings.memory(&instance).await.launcher_mb, 2048);
    game.settings.set_last_view(shown.clone()).await.unwrap();
    assert_eq!(game.settings.opening().await.last, shown);
}

#[tokio::test]
async fn time_played_is_counted_from_the_window_on_and_adds_up_over_runs() {
    let (game, instance, profile, _dir) = game("play-time").await;
    let game = game.seeing_windows(|_| true);
    assert_eq!(game.settings.playtime(&instance).await.played_seconds, 0);

    game.play(&instance, &profile, player("sleeper"), None, || {})
        .await
        .unwrap();
    let first = game.settings.playtime(&instance).await.played_seconds;
    assert!((1..=10).contains(&first), "{first}");

    game.play(&instance, &profile, player("sleeper"), None, || {})
        .await
        .unwrap();
    let second = game.settings.playtime(&instance).await.played_seconds;
    assert!(second > first, "{second} after {first}");

    let stored: serde_json::Value =
        serde_json::from_slice(&std::fs::read(instance.folder().join("launcher.json")).unwrap())
            .unwrap();
    assert_eq!(stored["playedSeconds"], second);
    assert!(stored["lastPlayedAt"].is_u64());
}

#[tokio::test]
async fn time_played_is_stored_while_the_game_runs() {
    let (game, instance, profile, _dir) = game("play-time-saved").await;
    let game = game
        .seeing_windows(|_| true)
        .saving_playtime_every(Duration::from_millis(300));

    let game = std::sync::Arc::new(game);
    let run = tokio::spawn({
        let (game, instance, profile) = (game.clone(), instance.clone(), profile.clone());
        async move {
            game.play(&instance, &profile, player("sleeper"), None, || {})
                .await
        }
    });
    let while_running = loop {
        let played = game.settings.playtime(&instance).await.played_seconds;
        if played >= 1 || run.is_finished() {
            break played;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    };

    run.await.unwrap().unwrap();
    assert!(while_running >= 1, "{while_running}");
    assert!(game.settings.playtime(&instance).await.played_seconds >= while_running);
}

#[tokio::test]
async fn a_run_whose_window_never_shows_counts_nothing() {
    let (game, instance, profile, _dir) = game("play-time-no-window").await;
    let game = game.seeing_windows(|_| false);

    game.play(&instance, &profile, player("sleeper"), None, || {})
        .await
        .unwrap();

    assert_eq!(game.settings.playtime(&instance).await.played_seconds, 0);
    let stored: serde_json::Value =
        serde_json::from_slice(&std::fs::read(instance.folder().join("launcher.json")).unwrap())
            .unwrap();
    assert!(stored.get("playedSeconds").is_none());
}

async fn set_launcher_hooks(game: &Game, pre_launch: &str, wrapper: &str, post_exit: &str) {
    game.settings
        .save_launcher_settings(LauncherChange {
            texts: TextsChange {
                pre_launch: Some(pre_launch.to_owned()),
                pre_launch_on: Some(true),
                wrapper: Some(wrapper.to_owned()),
                wrapper_on: Some(true),
                post_exit: Some(post_exit.to_owned()),
                post_exit_on: Some(true),
                ..TextsChange::default()
            },
            ..LauncherChange::default()
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn a_failing_pre_launch_command_cancels_the_launch_with_its_output() {
    let (game, instance, profile, dir) = game("play-pre-launch").await;
    let script = hook_script(&dir);
    set_launcher_hooks(&game, &format!("\"{script}\" fail"), "", "").await;

    let error = game
        .play(&instance, &profile, player("matej"), None, || {})
        .await
        .unwrap_err();

    let GameError::Hook(failure) = error else {
        panic!("{error}");
    };
    assert_eq!(failure.hook, Hook::PreLaunch);
    assert_eq!(
        failure.problem,
        "The pre-launch command ended with exit code 7."
    );
    assert!(
        failure.output.contains("for Createrington"),
        "{}",
        failure.output
    );
    assert!(failure.output.contains("something went wrong"));
    assert!(!dir.join("logs").join(LOG).exists());
    assert_eq!(game.settings.last_played(&instance).await, None);
    assert!(!game.is_running(&instance.id));
}

#[tokio::test]
async fn the_game_starts_through_the_wrapper_and_a_failing_post_exit_command_is_reported() {
    let (game, instance, profile, dir) = game("play-wrapper").await;
    let script = hook_script(&dir);
    let wrapper = wrapper_script(&dir);
    set_launcher_hooks(
        &game,
        &format!("\"{script}\" ok"),
        &format!("\"{wrapper}\""),
        &format!("\"{script}\" fail"),
    )
    .await;

    let exit = game
        .play(&instance, &profile, player("matej"), None, || {})
        .await
        .unwrap();

    assert_eq!(exit.end, GameEnd::Closed);
    let post_exit = exit.post_exit.unwrap();
    assert_eq!(post_exit.hook, Hook::PostExit);
    assert_eq!(
        post_exit.problem,
        "The post-exit command ended with exit code 7."
    );
    let log = std::fs::read_to_string(dir.join("logs").join(LOG)).unwrap();
    let program = Path::new(&wrapper).file_name().unwrap().to_string_lossy();
    assert!(log.contains(&format!(" through {program}\n")), "{log}");
    assert!(log.contains("wrapped for Createrington"), "{log}");
    assert!(log.contains("game output"), "{log}");
}

#[tokio::test]
async fn the_logs_name_the_program_of_a_command_and_nothing_it_was_given_or_printed() {
    keep_log();
    let (game, instance, profile, dir) = game("play-quiet-logs").await;
    let script = hook_script(&dir);
    let program = Path::new(&script).file_name().unwrap().to_string_lossy();
    set_launcher_hooks(
        &game,
        &format!("\"{script}\" ok --token=hunter2-before"),
        &format!("\"{script}\" ok --password=hunter2-through"),
        &format!("\"{script}\" fail --key=hunter2-after"),
    )
    .await;

    let exit = game
        .play(&instance, &profile, player("matej"), None, || {})
        .await
        .unwrap();

    let printed = exit.post_exit.unwrap().output;
    assert!(printed.contains("something went wrong"), "{printed}");
    let game_log = std::fs::read_to_string(dir.join("logs").join(LOG)).unwrap();
    let headline = game_log.lines().next().unwrap();
    assert!(
        headline.ends_with(&format!(" through {program}")),
        "{headline}"
    );
    assert!(!game_log.contains("hunter2"), "{game_log}");
    let launcher_log = logged();
    for hook in ["pre-launch", "post-exit"] {
        let line = format!("running the {hook} command: {program}");
        assert!(launcher_log.contains(&line), "{launcher_log:#?}");
    }
    let told: Vec<_> = launcher_log
        .iter()
        .filter(|line| line.contains("hunter2") || line.contains("something went wrong"))
        .collect();
    assert!(told.is_empty(), "{told:#?}");
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_wrapper_still_open_for_writing_starts_the_game_once_it_is_closed() {
    let (game, instance, profile, dir) = game("play-wrapper-busy").await;
    let wrapper = wrapper_script(&dir);
    set_launcher_hooks(&game, "", &format!("\"{wrapper}\""), "").await;
    let held = std::fs::OpenOptions::new()
        .append(true)
        .open(&wrapper)
        .unwrap();
    let playing = game.play(&instance, &profile, player("matej"), None, || {});
    let releasing = async {
        tokio::time::sleep(Duration::from_millis(150)).await;
        drop(held);
    };

    let (exit, ()) = tokio::join!(playing, releasing);

    assert_eq!(exit.unwrap().end, GameEnd::Closed);
}

#[tokio::test]
async fn a_wrapper_that_cannot_be_started_is_named_instead_of_the_game() {
    let (game, instance, profile, _dir) = game("play-wrapper-missing").await;
    set_launcher_hooks(&game, "", "no-such-wrapper-anywhere", "").await;

    let error = game
        .play(&instance, &profile, player("matej"), None, || {})
        .await
        .unwrap_err();

    let GameError::Hook(failure) = error else {
        panic!("{error}");
    };
    assert_eq!(failure.hook, Hook::Wrapper);
    assert!(
        failure
            .problem
            .starts_with("Could not start the wrapper command: "),
        "{}",
        failure.problem
    );
}

#[tokio::test]
async fn stop_ends_the_game_a_wrapper_started_and_not_only_the_wrapper() {
    let (game, instance, profile, dir) = game("play-wrapper-stop").await;
    let wrapper = wrapper_script(&dir);
    set_launcher_hooks(&game, "", &format!("\"{wrapper}\""), "").await;
    let game = std::sync::Arc::new(game);
    let read_log = || std::fs::read_to_string(dir.join("logs").join(LOG)).unwrap_or_default();

    let run = tokio::spawn({
        let (game, instance, profile) = (game.clone(), instance.clone(), profile.clone());
        async move {
            game.play(&instance, &profile, player("sleeper"), None, || {})
                .await
        }
    });
    let started = async {
        while !read_log().contains("game output") {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(10), started)
        .await
        .unwrap();
    assert!(game.stop(&instance.id));
    let exit = tokio::time::timeout(Duration::from_secs(10), run)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(exit.end, GameEnd::Stopped);

    tokio::time::sleep(Duration::from_secs(3)).await;
    let log = read_log();
    assert!(!log.contains("awake"), "{log}");
}

#[cfg(any(windows, target_os = "linux"))]
#[tokio::test]
async fn the_window_of_a_game_a_wrapper_started_is_looked_for_beyond_the_wrapper() {
    use std::sync::atomic::{AtomicBool, Ordering};

    static SHOWN: AtomicBool = AtomicBool::new(false);

    let (game, instance, profile, dir) = game("play-wrapper-window").await;
    let wrapper = wrapper_script(&dir);
    set_launcher_hooks(&game, "", &format!("\"{wrapper}\""), "").await;
    let game = game.seeing_windows(|processes| processes.len() > 1);

    let exit = game
        .play(&instance, &profile, player("sleeper"), None, || {
            SHOWN.store(true, Ordering::SeqCst)
        })
        .await
        .unwrap();

    assert_eq!(exit.end, GameEnd::Closed);
    assert!(SHOWN.load(Ordering::SeqCst));
}

#[tokio::test]
async fn stop_during_the_pre_launch_command_ends_the_run_before_the_game() {
    let (game, instance, profile, dir) = game("play-pre-launch-stop").await;
    let script = hook_script(&dir);
    set_launcher_hooks(&game, &format!("\"{script}\" sleep"), "", "").await;
    let playing = game.play(&instance, &profile, player("matej"), None, || {});
    let stopping = async {
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(game.stop(&instance.id));
    };

    let (exit, ()) = tokio::join!(playing, stopping);

    assert_eq!(exit.unwrap(), GameExit::stopped_early());
    assert!(!dir.join("logs").join(LOG).exists());
}

#[tokio::test]
async fn the_steps_around_the_game_run_after_the_pre_launch_command_and_before_the_post_exit_one() {
    let (game, instance, profile, dir) = game("play-around").await;
    let script = hook_script(&dir);
    let pre_launch = dir.join("pre-launch");
    set_launcher_hooks(
        &game,
        &format!("\"{script}\" touch \"{}\"", pre_launch.display()),
        "",
        &format!("\"{script}\" fail"),
    )
    .await;
    let marker = dir.join("after-exit");
    let world = instance.folder().join("saves").join("Home");
    std::fs::create_dir_all(&world).unwrap();
    std::fs::write(world.join("level.dat"), "level").unwrap();
    let noted = Saves::new(launcher_testing::remove)
        .worlds_before(&instance)
        .await;
    assert_ne!(noted, WorldsBefore::default());

    let exit = game
        .play_when(
            &instance,
            &profile,
            player("matej"),
            None,
            || Ok(()),
            || {},
            Around {
                before: || async {
                    assert!(game.is_running(&instance.id));
                    assert!(pre_launch.is_file());
                    noted.clone()
                },
                after: |worlds: WorldsBefore, ended_badly: bool| {
                    let (game, instance, marker) = (&game, &instance, &marker);
                    let noted = &noted;
                    async move {
                        assert_eq!(worlds, *noted);
                        assert!(!ended_badly);
                        assert!(game.is_running(&instance.id));
                        assert!(game.stop(&instance.id));
                        tokio::time::sleep(Duration::from_millis(300)).await;
                        std::fs::write(marker, "ran").unwrap();
                        Some(BackupsMade {
                            worlds: 2,
                            failed: 0,
                            problem: None,
                        })
                    }
                },
            },
        )
        .await
        .unwrap();

    assert_eq!(exit.end, GameEnd::Closed);
    assert_eq!(
        exit.backups,
        Some(BackupsMade {
            worlds: 2,
            failed: 0,
            problem: None,
        })
    );
    assert!(marker.is_file());
    assert_eq!(
        exit.post_exit.map(|failure| failure.problem),
        Some("The post-exit command ended with exit code 7.".to_owned())
    );
}

#[tokio::test]
async fn the_step_after_a_crashed_or_stopped_game_is_told_so() {
    let (game, instance, profile, _dir) = game("play-around-crash").await;
    let told = std::sync::Arc::new(Mutex::new(Vec::new()));
    let around = || Around {
        before: || async { WorldsBefore::default() },
        after: {
            let told = Arc::clone(&told);
            move |_, ended_badly| async move {
                told.lock().unwrap().push(ended_badly);
                None
            }
        },
    };

    game.play_when(
        &instance,
        &profile,
        player("crasher"),
        None,
        || Ok(()),
        || {},
        around(),
    )
    .await
    .unwrap();
    let playing = game.play_when(
        &instance,
        &profile,
        player("sleeper"),
        None,
        || Ok(()),
        || {},
        around(),
    );
    let stopping = async {
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(game.stop(&instance.id));
    };
    let (stopped, ()) = tokio::join!(playing, stopping);
    assert_eq!(stopped.unwrap().end, GameEnd::Stopped);
    game.play_when(
        &instance,
        &profile,
        player("matej"),
        None,
        || Ok(()),
        || {},
        around(),
    )
    .await
    .unwrap();

    assert_eq!(*told.lock().unwrap(), [true, true, false]);
}

#[tokio::test]
async fn the_post_exit_command_runs_after_a_game_stopped_twice() {
    let (game, instance, profile, dir) = game("play-stop-twice").await;
    let script = hook_script(&dir);
    set_launcher_hooks(&game, "", "", &format!("\"{script}\" fail")).await;
    let playing = game.play(&instance, &profile, player("sleeper"), None, || {});
    let stopping = async {
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(game.stop(&instance.id));
        assert!(game.stop(&instance.id));
    };

    let (exit, ()) = tokio::join!(playing, stopping);

    let exit = exit.unwrap();
    assert_eq!(exit.end, GameEnd::Stopped);
    assert_eq!(
        exit.post_exit.map(|failure| failure.problem),
        Some("The post-exit command ended with exit code 7.".to_owned())
    );
}

#[test]
fn the_java_arguments_a_hook_sees_are_the_memory_and_the_flags() {
    assert_eq!(java_args(6144, &[]), "-Xmx6144M");
    assert_eq!(
        java_args(2048, &["-XX:+UseZGC".to_owned(), "-Dname=a b".to_owned()]),
        "-Xmx2048M -XX:+UseZGC \"-Dname=a b\""
    );
}

const NOTE: &str = "running-game.json";

fn next_launcher(dir: &Path) -> Game {
    game_in(dir).noting_runs_at(dir.join(NOTE))
}

#[cfg(any(windows, target_os = "linux"))]
async fn left_running(dir: &Path, instance: &Instance, profile: &LaunchProfile) {
    let game = std::sync::Arc::new(next_launcher(dir));
    let run = tokio::spawn({
        let (game, instance, profile) = (game.clone(), instance.clone(), profile.clone());
        async move {
            game.play(&instance, &profile, player("sleeper"), None, || {})
                .await
        }
    });
    let log = dir.join("logs").join(LOG);
    launcher_testing::until("the game to run and to be noted", || {
        let printed = std::fs::read_to_string(&log).unwrap_or_default();
        dir.join(NOTE).is_file() && printed.contains("game output")
    })
    .await;
    run.abort();
    assert!(run.await.unwrap_err().is_cancelled());
}

#[cfg(any(windows, target_os = "linux"))]
#[tokio::test]
async fn a_run_left_behind_counts_as_running_and_is_seen_to_its_end() {
    let (game, instance, profile, dir) = game("found").await;
    let script = hook_script(&dir);
    let post_exit = dir.join("post-exit");
    let command = format!("\"{script}\" touch \"{}\"", post_exit.display());
    set_launcher_hooks(&game, "", "", &command).await;
    left_running(&dir, &instance, &profile).await;
    let next = next_launcher(&dir).seeing_windows(|_| true);

    let found = next.find_run().unwrap();

    assert!(found.is_on());
    assert_eq!(found.instance, instance.id);
    assert!(next.is_running(&instance.id));
    assert_eq!(next.running(), Some(instance.id.clone()));
    let second = next
        .play(&instance, &profile, player("matej"), None, || {})
        .await;
    assert!(matches!(second, Err(GameError::AlreadyRunning)));
    let backups = next
        .follow_found(
            found,
            &instance,
            async { Ok(profile.clone()) },
            || {},
            |_, ended_badly| {
                let (next, instance, log) = (&next, &instance, dir.join("logs").join(LOG));
                let noted = dir.join(NOTE);
                let post_exit = &post_exit;
                async move {
                    assert!(ended_badly);
                    assert!(next.is_running(&instance.id));
                    assert!(noted.is_file());
                    assert!(!post_exit.exists());
                    let printed = std::fs::read_to_string(log).unwrap();
                    assert!(printed.contains("awake"), "{printed}");
                    Some(BackupsMade {
                        worlds: 1,
                        failed: 0,
                        problem: None,
                    })
                }
            },
        )
        .await;

    assert_eq!(backups.map(|made| made.worlds), Some(1));
    assert!(post_exit.is_file());
    assert!(!dir.join(NOTE).exists());
    assert!(!next.is_any_running());
    assert!(next.settings.playtime(&instance).await.played_seconds >= 1);
    assert!(next.find_run().is_none());
}

#[cfg(any(windows, target_os = "linux"))]
#[tokio::test]
async fn stop_ends_a_run_left_behind_with_all_a_wrapper_started() {
    let (game, instance, profile, dir) = game("found-stop").await;
    let wrapper = wrapper_script(&dir);
    set_launcher_hooks(&game, "", &format!("\"{wrapper}\""), "").await;
    left_running(&dir, &instance, &profile).await;
    let next = next_launcher(&dir);
    let found = next.find_run().unwrap();

    let following = next.follow_found(
        found,
        &instance,
        async { Ok(profile.clone()) },
        || {},
        |_, _| async { None },
    );
    let stopping = async {
        assert!(next.stop(&instance.id));
    };
    let both = async { tokio::join!(following, stopping) };
    tokio::time::timeout(Duration::from_secs(10), both)
        .await
        .unwrap();

    assert!(!next.is_any_running());
    tokio::time::sleep(Duration::from_secs(3)).await;
    let log = std::fs::read_to_string(dir.join("logs").join(LOG)).unwrap();
    assert!(log.contains("game output"), "{log}");
    assert!(!log.contains("awake"), "{log}");
}

#[cfg(any(windows, target_os = "linux"))]
#[tokio::test]
async fn a_run_that_ended_unseen_has_its_worlds_backed_up_and_runs_no_post_exit_command() {
    let (game, instance, profile, dir) = game("found-ended").await;
    let script = hook_script(&dir);
    let post_exit = dir.join("post-exit");
    let command = format!("\"{script}\" touch \"{}\"", post_exit.display());
    set_launcher_hooks(&game, "", "", &command).await;
    left_running(&dir, &instance, &profile).await;
    let note = RunNotes::at(dir.join(NOTE)).read().unwrap();
    launcher_testing::until("the game to end", || note.process.find().is_none()).await;
    let next = next_launcher(&dir);

    let found = next.find_run().unwrap();

    assert!(!found.is_on());
    assert!(next.is_running(&instance.id));
    let told = std::sync::Arc::new(Mutex::new(None));
    next.follow_found(
        found,
        &instance,
        async { Ok(profile.clone()) },
        || panic!("no window is shown"),
        |worlds, ended_badly| {
            let told = told.clone();
            async move {
                *told.lock().unwrap() = Some((worlds, ended_badly));
                None
            }
        },
    )
    .await;
    assert_eq!(*told.lock().unwrap(), Some((note.worlds, true)));
    assert!(!post_exit.exists());
    assert!(!dir.join(NOTE).exists());
    assert!(!next.is_any_running());
}

#[cfg(any(windows, target_os = "linux"))]
#[tokio::test]
async fn a_process_that_got_the_id_later_is_not_the_game() {
    let dir = Scratch::new("found-other-process");
    let instance = instance_in(&dir).await;
    let mine = crate::process::ProcessMark::of(std::process::id()).unwrap();
    assert!(mine.find().is_some());
    let mut other = serde_json::to_value(&mine).unwrap();
    other["started"] = "1".into();
    let note = crate::run_note::RunNote {
        instance: instance.id.clone(),
        process: serde_json::from_value(other).unwrap(),
        worlds: WorldsBefore::default(),
    };
    RunNotes::at(dir.join(NOTE)).write(note).await;

    assert!(!next_launcher(&dir).find_run().unwrap().is_on());
}

#[cfg(any(windows, target_os = "linux"))]
#[tokio::test]
async fn a_run_whose_instance_cannot_be_read_counts_until_its_game_ends() {
    let (_, instance, profile, dir) = game("found-wait-out").await;
    left_running(&dir, &instance, &profile).await;
    let next = next_launcher(&dir);
    let found = next.find_run().unwrap();
    let note = RunNotes::at(dir.join(NOTE)).read().unwrap();

    next.wait_out(found).await;

    assert!(note.process.find().is_none());
    assert!(!dir.join(NOTE).exists());
    assert!(!next.is_any_running());
}

#[tokio::test]
async fn a_run_seen_to_its_end_leaves_no_note_and_neither_does_one_that_never_started() {
    let (_, instance, profile, dir) = game("found-none").await;
    let game = next_launcher(&dir);
    assert!(game.find_run().is_none());

    for who in ["matej", "crasher"] {
        game.play(&instance, &profile, player(who), None, || {})
            .await
            .unwrap();
        assert!(!dir.join(NOTE).exists());
    }
    assert!(game.find_run().is_none());
    assert!(!game.is_any_running());

    std::fs::write(dir.join(NOTE), "not a note").unwrap();
    assert!(game.find_run().is_none());
    assert!(!dir.join(NOTE).exists());
    assert!(!game.is_any_running());
}

#[tokio::test]
async fn the_output_of_the_last_run_and_of_the_one_before_is_read_by_lines() {
    let dir = Scratch::new("run-log-lines");
    let instance = instance_in(&dir).await;
    let game = game_in(&dir);
    let mask = Mask::of(Vec::new());
    let last_two = || LinesAsked {
        from: LinesFrom::End,
        most: 2,
        containing: None,
    };

    let none = game.log_lines(&instance, Run::Last, last_two(), &mask);
    assert_eq!(none.await.unwrap(), None);

    let logs = dir.join("logs");
    std::fs::create_dir_all(&logs).unwrap();
    std::fs::write(logs.join(LOG), "started\nloading\nstopping\n").unwrap();
    let last = game
        .log_lines(&instance, Run::Last, last_two(), &mask)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(last.text, "loading\nstopping");
    assert_eq!(last.span, Some((2, 3)));
    assert_eq!(last.lines_in_all, 3);
    let file = game.log_file(&instance, Run::Last).await.unwrap().unwrap();
    assert_eq!(file.path, logs.join(LOG));
    assert_eq!(file.bytes, 25);
    assert_eq!(game.log_file(&instance, Run::Previous).await.unwrap(), None);

    let before = game.log_lines(&instance, Run::Previous, last_two(), &mask);
    assert_eq!(before.await.unwrap(), None);
    std::fs::write(logs.join(PREVIOUS_LOG), "the run before\n").unwrap();
    let before = game
        .log_lines(&instance, Run::Previous, last_two(), &mask)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(before.text, "the run before");
}

#[tokio::test]
async fn the_last_start_of_an_instance_is_kept_with_how_far_it_came_and_how_it_ended() {
    let (game, instance, mut profile, dir) = game("starts-kept").await;
    let other = other_instance_in(&dir).await;
    let game = std::sync::Arc::new(game);
    assert_eq!(game.last_start(&instance.id), None);
    let before = seconds_now();

    let run = tokio::spawn({
        let (game, instance, profile) = (game.clone(), instance.clone(), profile.clone());
        async move {
            game.play(&instance, &profile, player("sleeper"), None, || {})
                .await
        }
    });
    let runs = async {
        let state = || game.last_start(&instance.id).map(|start| start.state);
        while state() != Some(StartState::Running) {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(10), runs)
        .await
        .unwrap();
    let running = game.last_start(&instance.id).unwrap();
    assert!(running.at >= before && running.at <= seconds_now());
    assert!(running.state.is_on());

    game.note_not_started(&instance.id, "asked for twice");
    assert_eq!(game.last_start(&instance.id), Some(running.clone()));
    assert!(game.stop(&instance.id));
    run.await.unwrap().unwrap();
    let stopped = game.last_start(&instance.id).unwrap();
    assert_eq!(stopped.number, running.number);
    assert!(matches!(
        stopped.state,
        StartState::Ended {
            end: GameEnd::Stopped,
            at
        } if at >= running.at
    ));
    assert_eq!(game.last_start(&other.id), None);

    game.play(&instance, &profile, player("crasher"), None, || {})
        .await
        .unwrap();
    let crashed = game.last_start(&instance.id).unwrap();
    assert!(crashed.number > stopped.number);
    assert!(matches!(
        crashed.state,
        StartState::Ended {
            end: GameEnd::Crashed { code: Some(3), .. },
            ..
        }
    ));

    profile.java = dir.join("no-such-java");
    let failed = game
        .play(&instance, &profile, player("matej"), None, || {})
        .await
        .unwrap_err();
    let unstarted = game.last_start(&instance.id).unwrap();
    assert!(unstarted.number > crashed.number);
    let why = failed.to_string();
    assert_eq!(unstarted.state, StartState::NotStarted { why });

    game.note_not_started(&other.id, "No player is signed in.");
    let refused = game.last_start(&other.id).unwrap();
    assert!(refused.number > unstarted.number);
    let why = "No player is signed in.".to_owned();
    assert_eq!(refused.state, StartState::NotStarted { why });
    assert_eq!(game.last_start(&instance.id), Some(unstarted));
}
