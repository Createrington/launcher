use std::path::Path;

use launcher_testing::Scratch;

use launcher_api::ReleaseLevel;

use super::*;
use crate::{
    error::GameFailureKind,
    game_window::WhilePlaying,
    java::JavaProblem,
    jvm_settings::{JavaSetting, OtherJava},
    notices::LauncherUpdates,
    overridable::Own,
    overrides::PickedJava,
    preferences::{Language, Permission, ReduceMotion, StartPage, Theme},
    sources::ContentSite,
    testing::{
        fake_java, fake_java_info, instance_in, other_instance_in, profile_asking_for, settings_in,
    },
};

const NO_CONTEXT: JvmContext<'static> = JvmContext {
    profile: None,
    others: &[],
};

fn launcher_memory(memory_mb: u64) -> LauncherChange {
    LauncherChange {
        memory_mb: Some(memory_mb),
        ..LauncherChange::default()
    }
}

#[tokio::test]
async fn launchers_memory_is_stored_outside_the_instance() {
    let dir = Scratch::new("save-launcher-memory");
    let settings = settings_in(&dir);
    let instance = instance_in(&dir).await;
    let default = settings.memory(&instance).await;
    assert!(default.launcher_mb >= default.min_mb && default.launcher_mb <= default.max_mb);
    assert!(!dir.join("settings.json").exists());

    let stored = settings
        .save_launcher_settings(launcher_memory(default.min_mb + 100))
        .await
        .unwrap();

    assert_eq!(stored.memory.launcher_mb, default.min_mb);
    assert_eq!(
        settings.memory(&instance).await.in_effect_mb(),
        default.min_mb
    );
    assert!(dir.join("settings.json").is_file());
    assert!(!instance.folder().join("launcher.json").exists());
}

#[tokio::test]
async fn start_settings_are_read_from_the_file_in_one_go() {
    let dir = Scratch::new("start-settings");
    let settings = settings_in(&dir);
    let defaults = settings.start_settings().await;
    assert_eq!(defaults.window.theme, Theme::Dark);
    assert!(!defaults.verbose_logging);
    assert_eq!(defaults.parallel_downloads.count(), 16);

    std::fs::write(
        dir.join("settings.json"),
        br#"{"theme":"light","interfaceScale":120,"systemWindowFrame":true,"verboseLogging":true,"parallelDownloads":4}"#,
    )
    .unwrap();
    let stored = settings.start_settings().await;

    assert_eq!(stored.window.theme, Theme::Light);
    assert_eq!(stored.window.interface_scale.percent(), 120);
    assert!(stored.window.system_window_frame);
    assert!(stored.verbose_logging);
    assert_eq!(stored.parallel_downloads.count(), 4);
}

#[tokio::test]
async fn every_launcher_change_is_stored_in_one_write_and_defaults_are_left_out() {
    let dir = Scratch::new("save-launcher-all");
    let settings = settings_in(&dir);
    let settings_file = dir.join("settings.json");
    let defaults = settings.launcher_settings().await;
    assert!(defaults.preferences.discord_presence);
    assert!(
        defaults.preferences.discord_shows_modpack && !defaults.preferences.discord_shows_server
    );
    assert_eq!(
        settings.start_settings().await.parallel_downloads.count(),
        16
    );

    let stored = settings
        .save_launcher_settings(LauncherChange {
            memory_mb: None,
            java: None,
            texts: TextsChange {
                extra_flags: Some(" -XX:+UseZGC ".into()),
                extra_flags_on: None,
                environment: Some("A=1".into()),
                environment_on: Some(true),
                pre_launch: Some(" sync.exe pull \"$INST_DIR\" ".into()),
                pre_launch_on: Some(true),
                wrapper: Some("gamemoderun".into()),
                wrapper_on: None,
                post_exit: None,
                post_exit_on: Some(true),
            },
            window_size: Some(WindowSize {
                width: 1280,
                height: 720,
            }),
            window_size_on: Some(true),
            preferences: PreferencesChange {
                fullscreen: Some(true),
                while_playing: Some(WhilePlaying::Open),
                back_after_game: Some(false),
                backups_on_exit: Some(true),
                discord_presence: Some(false),
                discord_shows_modpack: Some(false),
                discord_shows_server: Some(true),
                start_page: Some(StartPage::Library),
                servers_shown: Some(false),
                saves_shown: Some(true),
                screenshots_shown: Some(false),
                schematics_shown: None,
                createrington_packs_shown: Some(false),
                curseforge_shown: Some(false),
                modrinth_shown: None,
                default_site: Some(ContentSite::Modrinth),
                update_releases: Some(ReleaseLevel::Release),
                content_updates_on_start: Some(true),
                launcher_updates: Some(LauncherUpdates::Automatic),
                release_notes_shown: Some(false),
                finished_notifications: Some(false),
                update_notifications: Some(false),
                crash_notifications: Some(false),
                failure_notifications: Some(false),
                desktop_notifications: Some(false),
                system_window_frame: Some(true),
                verbose_logging: Some(true),
                ai_clients: Some(true),
                ai_client_logs: Some(Permission::Ask),
                ai_client_instances: Some(Permission::Allow),
                reduce_motion: Some(ReduceMotion::Off),
                theme: Some(Theme::System),
                language: Some(serde_json::from_value(serde_json::json!("sk")).unwrap()),
            },
            backups_kept: Some(50),
            parallel_downloads: Some(32),
            interface_scale: Some(126),
        })
        .await
        .unwrap();

    assert_eq!(stored.preferences.theme, Theme::System);
    assert_eq!(stored.preferences.language.code(), "sk");
    assert!(!stored.preferences.curseforge_shown && stored.preferences.modrinth_shown);
    assert_eq!(stored.preferences.default_site, ContentSite::Modrinth);
    assert_eq!(stored.preferences.update_releases, ReleaseLevel::Release);
    assert!(stored.preferences.content_updates_on_start);
    assert_eq!(settings.release_level().await, ReleaseLevel::Release);
    assert_eq!(
        stored.preferences.launcher_updates,
        LauncherUpdates::Automatic
    );
    assert_eq!(
        settings.launcher_updates().await,
        LauncherUpdates::Automatic
    );
    let notifications = settings.notifications().await;
    assert!(
        !notifications.finished
            && !notifications.updates
            && !notifications.crashes
            && !notifications.failures
            && !notifications.desktop
    );
    assert_eq!(
        stored.window_size,
        Some(WindowSize {
            width: 1280,
            height: 720
        })
    );
    assert!(stored.window_size_on && stored.preferences.fullscreen);
    assert_eq!(stored.preferences.while_playing, WhilePlaying::Open);
    assert!(!stored.preferences.back_after_game);
    assert!(stored.preferences.backups_on_exit);
    assert_eq!(stored.backups_kept.count, 20);
    assert_eq!(stored.jvm.extra_flags, "-XX:+UseZGC");
    assert!(!stored.jvm.extra_flags_on);
    assert_eq!(stored.jvm.environment, "A=1");
    assert!(stored.jvm.environment_on);
    assert_eq!(stored.hooks.pre_launch, "sync.exe pull \"$INST_DIR\"");
    assert!(stored.hooks.pre_launch_on);
    assert_eq!(stored.hooks.wrapper, "gamemoderun");
    assert!(!stored.hooks.wrapper_on);
    assert_eq!(stored.hooks.post_exit, "");
    assert!(stored.hooks.post_exit_on);
    assert_eq!(
        stored.jvm.java,
        JavaSetting::Launcher {
            java: None,
            problem: None
        }
    );
    assert!(!stored.preferences.discord_presence);
    assert!(!stored.preferences.discord_shows_modpack && stored.preferences.discord_shows_server);
    assert_eq!(stored.parallel_downloads.count, 32);
    assert_eq!(stored.preferences.start_page, StartPage::Library);
    assert!(
        !stored.preferences.servers_shown
            && stored.preferences.saves_shown
            && !stored.preferences.screenshots_shown
    );
    assert!(stored.preferences.schematics_shown);
    assert_eq!(stored.interface_scale.percent, 130);
    assert_eq!(stored.preferences.reduce_motion, ReduceMotion::Off);
    assert_eq!(settings.launcher_settings().await, stored);
    assert_eq!(settings.interface_scale().await.percent(), 130);
    assert!(settings.opening().await.library);
    let mut written: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&settings_file).unwrap()).unwrap();
    // Outside the literal below, which holds as many settings as the macro expands.
    assert_eq!(written["aiClients"].take(), true);
    written.as_object_mut().unwrap().remove("aiClients");
    assert_eq!(written["aiClientLogs"].take(), "ask");
    written.as_object_mut().unwrap().remove("aiClientLogs");
    assert_eq!(written["aiClientInstances"].take(), "allow");
    written.as_object_mut().unwrap().remove("aiClientInstances");
    assert_eq!(
        written,
        serde_json::json!({
            "format": 1,
            "extraJvmFlags": "-XX:+UseZGC",
            "environment": "A=1",
            "environmentOn": true,
            "preLaunch": "sync.exe pull \"$INST_DIR\"",
            "preLaunchOn": true,
            "wrapper": "gamemoderun",
            "postExitOn": true,
            "windowSize": { "width": 1280, "height": 720 },
            "windowSizeOn": true,
            "fullscreen": true,
            "whilePlaying": "open",
            "backAfterGame": false,
            "backupsOnExit": true,
            "backupsKept": 20,
            "discordPresence": false,
            "discordShowsModpack": false,
            "discordShowsServer": true,
            "parallelDownloads": 32,
            "startPage": "library",
            "serversShown": false,
            "screenshotsShown": false,
            "createringtonPacksShown": false,
            "curseforgeShown": false,
            "defaultSite": "modrinth",
            "updateReleases": "release",
            "contentUpdatesOnStart": true,
            "launcherUpdates": "automatic",
            "releaseNotesShown": false,
            "finishedNotifications": false,
            "updateNotifications": false,
            "crashNotifications": false,
            "failureNotifications": false,
            "desktopNotifications": false,
            "systemWindowFrame": true,
            "verboseLogging": true,
            "interfaceScale": 130,
            "reduceMotion": "off",
            "theme": "system",
            "language": "sk"
        })
    );
    let refused = settings_in(&dir)
        .save_launcher_settings(LauncherChange {
            preferences: PreferencesChange {
                modrinth_shown: Some(false),
                ..PreferencesChange::default()
            },
            ..LauncherChange::default()
        })
        .await
        .unwrap_err();
    assert_eq!(refused.kind(), GameFailureKind::SitesHidden);
    assert!(
        settings
            .launcher_settings()
            .await
            .preferences
            .modrinth_shown
    );

    settings_in(&dir)
        .save_launcher_settings(LauncherChange {
            memory_mb: None,
            java: Some(Choice::Launcher),
            texts: TextsChange {
                extra_flags: Some(String::new()),
                extra_flags_on: Some(false),
                environment: Some(String::new()),
                environment_on: Some(false),
                pre_launch: Some(String::new()),
                pre_launch_on: Some(false),
                wrapper: Some(String::new()),
                wrapper_on: Some(false),
                post_exit: Some(String::new()),
                post_exit_on: Some(false),
            },
            window_size: None,
            window_size_on: Some(false),
            preferences: PreferencesChange {
                fullscreen: Some(false),
                while_playing: Some(WhilePlaying::Minimised),
                back_after_game: Some(true),
                backups_on_exit: Some(false),
                discord_presence: Some(true),
                discord_shows_modpack: Some(true),
                discord_shows_server: Some(false),
                start_page: Some(StartPage::LastOpened),
                servers_shown: Some(true),
                saves_shown: None,
                screenshots_shown: Some(true),
                schematics_shown: Some(true),
                createrington_packs_shown: Some(true),
                curseforge_shown: Some(true),
                modrinth_shown: Some(true),
                default_site: Some(ContentSite::Curseforge),
                update_releases: Some(ReleaseLevel::Alpha),
                content_updates_on_start: Some(false),
                launcher_updates: Some(LauncherUpdates::Ask),
                release_notes_shown: Some(true),
                finished_notifications: Some(true),
                update_notifications: Some(true),
                crash_notifications: Some(true),
                failure_notifications: Some(true),
                desktop_notifications: Some(true),
                system_window_frame: Some(false),
                verbose_logging: Some(false),
                ai_clients: Some(false),
                ai_client_logs: Some(Permission::Off),
                ai_client_instances: Some(Permission::Ask),
                reduce_motion: Some(ReduceMotion::System),
                theme: Some(Theme::Dark),
                language: Some(Language::default()),
            },
            backups_kept: Some(5),
            parallel_downloads: Some(16),
            interface_scale: Some(100),
        })
        .await
        .unwrap();
    assert_eq!(
        std::fs::read_to_string(&settings_file).unwrap(),
        "{\n  \"format\": 1,\n  \"windowSize\": {\n    \"width\": 1280,\n    \"height\": 720\n  }\n}"
    );
}

#[tokio::test]
async fn an_instance_takes_the_launchers_window_unless_it_has_its_own() {
    let dir = Scratch::new("save-options-window");
    let settings = settings_in(&dir);
    let instance = instance_in(&dir).await;
    let instance_file = instance.folder().join("launcher.json");
    let size = WindowSize {
        width: 1280,
        height: 720,
    };
    settings
        .save_launcher_settings(LauncherChange {
            window_size: Some(size),
            preferences: PreferencesChange {
                fullscreen: Some(true),
                ..PreferencesChange::default()
            },
            ..LauncherChange::default()
        })
        .await
        .unwrap();

    let off = settings.options(&instance, NO_CONTEXT).await.window;
    assert_eq!(off.launcher_size, None);
    assert!(off.launcher_fullscreen);
    assert_eq!(off.size, None);
    assert_eq!(off.fullscreen, None);

    settings
        .save_launcher_settings(LauncherChange {
            window_size_on: Some(true),
            ..LauncherChange::default()
        })
        .await
        .unwrap();
    let on = settings.options(&instance, NO_CONTEXT).await.window;
    assert_eq!(on.launcher_size, Some(size));

    let own = settings
        .save_options(
            &instance,
            NO_CONTEXT,
            OptionsChange {
                window_size: Some(Choice::Custom {
                    value: WindowSize {
                        width: 1920,
                        height: 1080,
                    },
                }),
                fullscreen: Some(Choice::Custom { value: false }),
                ..OptionsChange::default()
            },
        )
        .await
        .unwrap()
        .window;
    assert_eq!(
        own.size,
        Some(WindowSize {
            width: 1920,
            height: 1080
        })
    );
    assert_eq!(own.fullscreen, Some(false));
    assert_eq!(
        std::fs::read_to_string(&instance_file).unwrap(),
        "{\n  \"format\": 1,\n  \"windowSize\": {\n    \"width\": 1920,\n    \"height\": 1080\n  },\n  \"fullscreen\": false\n}"
    );

    let refused = settings
        .save_options(
            &instance,
            NO_CONTEXT,
            OptionsChange {
                content_management: Some(true),
                window_size: Some(Choice::Custom {
                    value: WindowSize {
                        width: 100,
                        height: 100,
                    },
                }),
                ..OptionsChange::default()
            },
        )
        .await;
    assert!(
        matches!(refused, Err(SettingsError::WindowSize(_))),
        "{refused:?}"
    );
    assert!(
        !settings
            .options(&instance, NO_CONTEXT)
            .await
            .content_management
    );

    let back = settings
        .save_options(
            &instance,
            NO_CONTEXT,
            OptionsChange {
                window_size: Some(Choice::Launcher),
                fullscreen: Some(Choice::Launcher),
                ..OptionsChange::default()
            },
        )
        .await
        .unwrap()
        .window;
    assert_eq!(back.size, None);
    assert_eq!(back.fullscreen, None);
    assert!(!instance_file.exists());
}

#[tokio::test]
async fn a_refused_launcher_change_stores_none_of_the_others() {
    let dir = Scratch::new("save-launcher-refused");
    let settings = settings_in(&dir);
    let settings_file = dir.join("settings.json");

    let flags = settings
        .save_launcher_settings(LauncherChange {
            preferences: PreferencesChange {
                discord_presence: Some(false),
                ..PreferencesChange::default()
            },
            texts: TextsChange {
                extra_flags: Some("-Xmx4G".into()),
                ..TextsChange::default()
            },
            ..LauncherChange::default()
        })
        .await;
    let environment = settings
        .save_launcher_settings(LauncherChange {
            preferences: PreferencesChange {
                discord_presence: Some(false),
                ..PreferencesChange::default()
            },
            texts: TextsChange {
                environment: Some("not a pair".into()),
                ..TextsChange::default()
            },
            ..LauncherChange::default()
        })
        .await;
    let java = settings
        .save_launcher_settings(LauncherChange {
            preferences: PreferencesChange {
                discord_presence: Some(false),
                ..PreferencesChange::default()
            },
            java: Some(Choice::Custom {
                value: dir.join("missing").join("javaw.exe"),
            }),
            ..LauncherChange::default()
        })
        .await;
    let size = settings
        .save_launcher_settings(LauncherChange {
            preferences: PreferencesChange {
                discord_presence: Some(false),
                ..PreferencesChange::default()
            },
            window_size: Some(WindowSize {
                width: 1280,
                height: 20000,
            }),
            ..LauncherChange::default()
        })
        .await;

    assert!(matches!(flags, Err(SettingsError::Flag(_))), "{flags:?}");
    assert!(
        matches!(environment, Err(SettingsError::Environment(_))),
        "{environment:?}"
    );
    assert!(
        matches!(java, Err(SettingsError::JavaRefused(JavaProblem::Missing))),
        "{java:?}"
    );
    assert!(
        matches!(size, Err(SettingsError::WindowSize(_))),
        "{size:?}"
    );
    assert!(!settings_file.exists());
    assert!(
        settings
            .launcher_settings()
            .await
            .preferences
            .discord_presence
    );
}

#[tokio::test]
async fn an_instance_takes_the_launchers_flags_unless_it_has_its_own_which_may_be_none() {
    let dir = Scratch::new("save-options-launcher-flags");
    let settings = settings_in(&dir);
    let instance = instance_in(&dir).await;
    let instance_file = instance.folder().join("launcher.json");
    settings
        .save_launcher_settings(LauncherChange {
            texts: TextsChange {
                extra_flags: Some("-XX:+UseZGC".into()),
                extra_flags_on: Some(true),
                environment: Some("A=1".into()),
                environment_on: Some(true),
                ..TextsChange::default()
            },
            ..LauncherChange::default()
        })
        .await
        .unwrap();

    let untouched = settings.options(&instance, NO_CONTEXT).await.jvm;
    assert_eq!(untouched.launcher_flags, "-XX:+UseZGC");
    assert_eq!(untouched.launcher_environment, "A=1");
    assert!(!untouched.extra_flags_on && !untouched.environment_on);

    let own = settings
        .save_options(
            &instance,
            NO_CONTEXT,
            OptionsChange {
                texts: TextsChange {
                    extra_flags: Some("-Dfoo=bar".into()),
                    extra_flags_on: Some(true),
                    ..TextsChange::default()
                },
                ..OptionsChange::default()
            },
        )
        .await
        .unwrap()
        .jvm;
    assert!(own.extra_flags_on);
    assert_eq!(own.extra_flags, "-Dfoo=bar");
    assert_eq!(
        std::fs::read_to_string(&instance_file).unwrap(),
        "{\n  \"format\": 1,\n  \"extraJvmFlags\": \"-Dfoo=bar\"\n}"
    );

    let none = settings
        .save_options(
            &instance,
            NO_CONTEXT,
            OptionsChange {
                texts: TextsChange {
                    extra_flags: Some(String::new()),
                    environment_on: Some(true),
                    ..TextsChange::default()
                },
                ..OptionsChange::default()
            },
        )
        .await
        .unwrap()
        .jvm;
    assert!(none.extra_flags_on && none.environment_on);
    assert_eq!(none.extra_flags, "");
    assert_eq!(
        std::fs::read_to_string(&instance_file).unwrap(),
        "{\n  \"format\": 1,\n  \"extraJvmFlagsOn\": true,\n  \"environmentOn\": true\n}"
    );

    let back = settings
        .save_options(
            &instance,
            NO_CONTEXT,
            OptionsChange {
                texts: TextsChange {
                    extra_flags_on: Some(false),
                    environment_on: Some(false),
                    ..TextsChange::default()
                },
                ..OptionsChange::default()
            },
        )
        .await
        .unwrap()
        .jvm;
    assert!(!back.extra_flags_on && !back.environment_on);
    assert!(!instance_file.exists());
}

#[tokio::test]
async fn a_launcher_change_that_changes_nothing_writes_no_file() {
    let dir = Scratch::new("save-launcher-unchanged");
    let settings = settings_in(&dir);

    let stored = settings
        .save_launcher_settings(LauncherChange {
            preferences: PreferencesChange {
                discord_presence: Some(true),
                ..PreferencesChange::default()
            },
            ..LauncherChange::default()
        })
        .await
        .unwrap();

    assert!(stored.preferences.discord_presence);
    assert!(!dir.join("settings.json").exists());
}

#[tokio::test]
async fn a_reset_forgets_every_launcher_setting_and_leaves_an_instance_its_own() {
    let dir = Scratch::new("reset-launcher");
    let settings = settings_in(&dir);
    let instance = instance_in(&dir).await;
    let settings_file = dir.join("settings.json");
    settings
        .save_launcher_settings(LauncherChange {
            preferences: PreferencesChange {
                discord_presence: Some(false),
                theme: Some(Theme::System),
                ..PreferencesChange::default()
            },
            ..LauncherChange::default()
        })
        .await
        .unwrap();
    settings
        .set_custom_memory(&instance, Some(2048))
        .await
        .unwrap();
    assert!(settings_file.is_file());

    let reset = settings.reset_launcher_settings().await.unwrap();

    assert!(reset.preferences.discord_presence);
    assert_eq!(reset.preferences.theme, Theme::Dark);
    assert_eq!(settings.launcher_settings().await, reset);
    assert!(!settings_file.exists());
    assert_eq!(settings.memory(&instance).await.in_effect_mb(), 2048);
    assert!(settings.reset_launcher_settings().await.is_ok());
}

#[tokio::test]
async fn content_management_is_off_until_it_is_turned_on_and_stays_with_the_instance() {
    let dir = Scratch::new("save-content-management");
    let settings = settings_in(&dir);
    let instance = instance_in(&dir).await;
    let instance_file = instance.folder().join("launcher.json");
    assert!(!settings.content_management(&instance).await);
    assert!(matches!(
        settings.check_content_management(&instance).await,
        Err(launcher_install::InstallError::ContentUnmanaged)
    ));

    let saved = settings
        .save_options(
            &instance,
            NO_CONTEXT,
            OptionsChange {
                content_management: Some(true),
                ..OptionsChange::default()
            },
        )
        .await
        .unwrap();

    assert!(saved.content_management);
    assert!(settings.content_management(&instance).await);
    assert!(settings.check_content_management(&instance).await.is_ok());
    assert_eq!(
        std::fs::read_to_string(&instance_file).unwrap(),
        "{\n  \"format\": 1,\n  \"contentManagement\": true\n}"
    );
    assert!(
        !settings
            .content_management(&other_instance_in(&dir).await)
            .await
    );

    settings
        .save_options(
            &instance,
            NO_CONTEXT,
            OptionsChange {
                content_management: Some(false),
                ..OptionsChange::default()
            },
        )
        .await
        .unwrap();
    assert!(!instance_file.exists());
}

#[tokio::test]
async fn an_instance_created_without_a_pack_manages_its_content_until_the_player_turns_it_off() {
    let dir = Scratch::new("save-content-managed");
    let settings = settings_in(&dir);
    let instance = instance_in(&dir).await;

    settings.manage_content(&instance).await;

    assert!(settings.check_content_management(&instance).await.is_ok());
    assert!(
        settings
            .options(&instance, NO_CONTEXT)
            .await
            .content_management
    );
    assert!(
        !settings
            .content_management(&other_instance_in(&dir).await)
            .await
    );

    let saved = settings
        .save_options(
            &instance,
            NO_CONTEXT,
            OptionsChange {
                content_management: Some(false),
                ..OptionsChange::default()
            },
        )
        .await
        .unwrap();

    assert!(!saved.content_management);
    assert!(!settings.content_management(&instance).await);
}

#[tokio::test]
async fn every_option_is_stored_in_one_write() {
    let dir = Scratch::new("save-options-all");
    let settings = settings_in(&dir);
    let instance = instance_in(&dir).await;
    let min_mb = settings.memory(&instance).await.min_mb;

    let saved = settings
        .save_options(
            &instance,
            NO_CONTEXT,
            OptionsChange {
                content_management: Some(true),
                memory: Some(Choice::Custom { value: min_mb }),
                java: Some(Choice::Launcher),
                texts: TextsChange {
                    extra_flags: Some("  -XX:+UseStringDeduplication ".into()),
                    extra_flags_on: Some(false),
                    environment: Some("MESA_GL_VERSION_OVERRIDE=4.5".into()),
                    environment_on: Some(false),
                    pre_launch: Some(" sync.exe pull ".into()),
                    pre_launch_on: Some(true),
                    wrapper: Some("gamemoderun".into()),
                    wrapper_on: Some(false),
                    post_exit: None,
                    post_exit_on: Some(true),
                },
                window_size: Some(Choice::Custom {
                    value: WindowSize {
                        width: 1280,
                        height: 720,
                    },
                }),
                fullscreen: Some(Choice::Custom { value: true }),
                backups_on_exit: Some(Choice::Custom { value: true }),
                backups_kept: Some(Choice::Custom { value: 0 }),
            },
        )
        .await
        .unwrap();

    assert_eq!(settings.options(&instance, NO_CONTEXT).await, saved);
    assert_eq!(saved.backups.on, Some(true));
    assert_eq!(saved.backups.kept, Some(1));
    assert!(!saved.backups.launcher_on);
    assert_eq!(saved.backups.launcher_kept.count, 5);
    assert_eq!(saved.hooks.pre_launch, "sync.exe pull");
    assert!(saved.hooks.pre_launch_on);
    assert_eq!(saved.hooks.wrapper, "gamemoderun");
    assert!(!saved.hooks.wrapper_on);
    assert_eq!(saved.hooks.post_exit, "");
    assert!(saved.hooks.post_exit_on);
    assert_eq!(saved.hooks.launcher_pre_launch, "");
    assert_eq!(
        saved.window.size,
        Some(WindowSize {
            width: 1280,
            height: 720
        })
    );
    assert_eq!(saved.window.fullscreen, Some(true));
    assert!(saved.content_management);
    assert_eq!(saved.memory.custom_mb, Some(min_mb));
    assert_eq!(saved.jvm.extra_flags, "-XX:+UseStringDeduplication");
    assert!(!saved.jvm.extra_flags_on);
    assert_eq!(saved.jvm.environment, "MESA_GL_VERSION_OVERRIDE=4.5");
    assert!(!saved.jvm.environment_on);
    let written: serde_json::Value =
        serde_json::from_slice(&std::fs::read(instance.folder().join("launcher.json")).unwrap())
            .unwrap();
    assert_eq!(
        written,
        serde_json::json!({
            "format": 1,
            "customMemoryMb": min_mb,
            "contentManagement": true,
            "extraJvmFlags": "-XX:+UseStringDeduplication",
            "extraJvmFlagsOn": false,
            "environment": "MESA_GL_VERSION_OVERRIDE=4.5",
            "environmentOn": false,
            "preLaunch": "sync.exe pull",
            "wrapper": "gamemoderun",
            "wrapperOn": false,
            "postExitOn": true,
            "windowSize": { "width": 1280, "height": 720 },
            "fullscreen": true,
            "backupsOnExit": true,
            "backupsKept": 1
        })
    );

    let back = settings
        .save_options(
            &instance,
            NO_CONTEXT,
            OptionsChange {
                memory: Some(Choice::Launcher),
                ..OptionsChange::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(back.memory.custom_mb, None);
    assert!(back.content_management);
}

#[tokio::test]
async fn a_refused_change_stores_none_of_the_others() {
    let dir = Scratch::new("save-options-refused");
    let settings = settings_in(&dir);
    let instance = instance_in(&dir).await;
    let instance_file = instance.folder().join("launcher.json");

    let flags = settings
        .save_options(
            &instance,
            NO_CONTEXT,
            OptionsChange {
                content_management: Some(true),
                texts: TextsChange {
                    extra_flags: Some("-Xmx4G".into()),
                    ..TextsChange::default()
                },
                ..OptionsChange::default()
            },
        )
        .await;
    let environment = settings
        .save_options(
            &instance,
            NO_CONTEXT,
            OptionsChange {
                content_management: Some(true),
                texts: TextsChange {
                    environment: Some("not a pair".into()),
                    ..TextsChange::default()
                },
                ..OptionsChange::default()
            },
        )
        .await;
    let java = settings
        .save_options(
            &instance,
            NO_CONTEXT,
            OptionsChange {
                content_management: Some(true),
                java: Some(Choice::Custom {
                    value: dir.join("missing").join("javaw.exe"),
                }),
                ..OptionsChange::default()
            },
        )
        .await;

    assert!(matches!(flags, Err(SettingsError::Flag(_))), "{flags:?}");
    assert!(
        matches!(environment, Err(SettingsError::Environment(_))),
        "{environment:?}"
    );
    assert!(
        matches!(java, Err(SettingsError::JavaRefused(JavaProblem::Missing))),
        "{java:?}"
    );
    assert!(!instance_file.exists());
    assert!(!settings.content_management(&instance).await);
}

fn picked_java(path: &Path) -> OptionsChange {
    OptionsChange {
        java: Some(Choice::Custom {
            value: path.to_owned(),
        }),
        ..OptionsChange::default()
    }
}

#[tokio::test]
async fn a_java_that_answers_is_kept_for_the_instance_and_shown_as_what_it_is() {
    let dir = Scratch::new("save-options-java");
    let settings = settings_in(&dir);
    let instance = instance_in(&dir).await;
    let other = other_instance_in(&dir).await;
    let profile = profile_asking_for(21);
    let path = fake_java(&dir, "21.0.8");
    let java = fake_java_info(&path, "21.0.8", 21);
    let context = JvmContext {
        profile: Some(&profile),
        others: &[],
    };

    let saved = settings
        .save_options(&instance, context, picked_java(&path))
        .await
        .unwrap();

    let shown = JavaSetting::Own {
        path: java.path.clone(),
        java: Some(java.clone()),
        problem: None,
    };
    assert_eq!(saved.jvm.java, shown);
    assert_eq!(settings.options(&instance, context).await.jvm.java, shown);
    let offered = JvmContext {
        profile: Some(&profile),
        others: std::slice::from_ref(&instance),
    };
    assert_eq!(
        settings.jvm(&other, offered).await.other_javas,
        vec![OtherJava {
            path: java.path.clone(),
            instance: instance.name.clone(),
            java: Some(java.clone()),
        }]
    );
    let picked = PickedJava {
        path: java.path.clone(),
        java: Some(java),
    };
    assert_eq!(
        settings.overrides(&[instance.clone(), other]).await.java,
        vec![Own {
            instance,
            value: picked
        }]
    );
}

#[tokio::test]
async fn a_java_too_old_for_the_game_is_refused_and_one_kept_before_the_game_was_known_says_so() {
    let dir = Scratch::new("save-options-old-java");
    let settings = settings_in(&dir);
    let instance = instance_in(&dir).await;
    let instance_file = instance.folder().join("launcher.json");
    let profile = profile_asking_for(21);
    let path = fake_java(&dir, "17.0.15");
    let java = fake_java_info(&path, "17.0.15", 17);
    let context = JvmContext {
        profile: Some(&profile),
        others: &[],
    };

    let refused = settings
        .save_options(&instance, context, picked_java(&path))
        .await
        .unwrap_err();
    assert_eq!(
        refused.to_string(),
        "Java 17.0.15 is too old for this version of Minecraft, which needs Java 21."
    );
    let too_old = JavaProblem::TooOld {
        java: java.clone(),
        needed: 21,
    };
    assert!(
        matches!(&refused, SettingsError::JavaRefused(problem) if *problem == too_old),
        "{refused:?}"
    );
    assert!(!instance_file.exists());

    let kept = settings
        .save_options(&instance, NO_CONTEXT, picked_java(&path))
        .await
        .unwrap();
    assert_eq!(
        kept.jvm.java,
        JavaSetting::Own {
            path: java.path.clone(),
            java: Some(java.clone()),
            problem: None,
        }
    );
    assert_eq!(
        settings.jvm(&instance, context).await.java,
        JavaSetting::Own {
            path: java.path.clone(),
            java: Some(java),
            problem: Some(too_old.to_string()),
        }
    );
}

#[test]
fn changes_read_what_the_window_sends() {
    let launcher: LauncherChange = serde_json::from_value(serde_json::json!({
        "parallelDownloads": 8,
        "wrapper": "gamemoderun",
        "theme": "light",
        "discordPresence": false
    }))
    .unwrap();
    assert_eq!(
        launcher,
        LauncherChange {
            parallel_downloads: Some(8),
            texts: TextsChange {
                wrapper: Some("gamemoderun".into()),
                ..TextsChange::default()
            },
            preferences: PreferencesChange {
                theme: Some(Theme::Light),
                discord_presence: Some(false),
                ..PreferencesChange::default()
            },
            ..LauncherChange::default()
        }
    );

    let options: OptionsChange = serde_json::from_value(serde_json::json!({
        "memory": { "kind": "custom", "value": 6144 },
        "java": { "kind": "custom", "value": "C:\\Java\\bin\\javaw.exe" },
        "extraFlagsOn": false
    }))
    .unwrap();
    assert_eq!(
        options,
        OptionsChange {
            memory: Some(Choice::Custom { value: 6144 }),
            java: Some(Choice::Custom {
                value: PathBuf::from("C:\\Java\\bin\\javaw.exe")
            }),
            texts: TextsChange {
                extra_flags_on: Some(false),
                ..TextsChange::default()
            },
            ..OptionsChange::default()
        }
    );
    let launcher_java: OptionsChange =
        serde_json::from_value(serde_json::json!({ "java": { "kind": "launcher" } })).unwrap();
    assert_eq!(launcher_java.java, Some(Choice::Launcher));
}

#[tokio::test]
async fn the_window_gets_every_launcher_setting_in_one_flat_record_defaults_included() {
    let dir = Scratch::new("launcher-values-wire");
    let settings = settings_in(&dir);

    let sent = serde_json::to_value(settings.launcher_settings().await).unwrap();

    let fields = sent.as_object().unwrap();
    assert!(!fields.contains_key("preferences"));
    assert_eq!(fields.len(), 41);
    assert_eq!(sent["discordPresence"], true);
    assert_eq!(sent["discordShowsServer"], false);
    assert_eq!(sent["theme"], "dark");
    assert_eq!(sent["aiClientLogs"], "off");
    assert_eq!(sent["aiClientInstances"], "ask");
    assert_eq!(sent["language"], "en");
    assert_eq!(sent["whilePlaying"], "minimised");
    assert_eq!(sent["windowSize"], serde_json::Value::Null);
    assert_eq!(sent["backupsKept"]["count"], 5);
    assert_eq!(sent["hooks"]["wrapperOn"], false);
}
