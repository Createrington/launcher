mod adapters;
mod commands;
mod error;
mod events;
mod mcp;
mod notify;
mod open;
mod plugins;
mod schemes;
mod window;

use std::{convert::Infallible, path::PathBuf, sync::Arc};

use launcher_auth::{system_vault, AccountsFile, Auth, Build, KeyringStore, MembershipFile};
use launcher_content::{Categories, Changelogs, CurseforgeKey, Modrinth, Searches};
use launcher_core::{
    config,
    crash::CrashNote,
    launch::{LaunchRequest, RestartNote},
    startup::Startup,
    time::seconds_now,
};
use launcher_game::{Game, Language, LogShare, Mask, Settings, StartSettings, WindowSettings};
use launcher_install::{AppHost, Installers, Instances, Layout, PackSites, ParallelDownloads};
use launcher_presence::Presence;
use launcher_saves::Saves;
use launcher_schematics::Schematics;
use launcher_screenshots::Screenshots;
use launcher_servers::Servers;
use launcher_shortcuts::Icons;
use launcher_skins::Skins;
use tauri::{App, Manager, WebviewWindowBuilder};

use crate::{
    adapters::{recycle, Keyring, ManagedSession},
    commands::{
        launcher::PendingCrash,
        settings::PendingSetAside,
        shortcuts::PendingLaunch,
        update::{PendingUpdate, Replacing, RunningUpdate, ShortcutStart, UpdateProgress},
    },
    events::EventName,
};

const MEMBERSHIP_FILE: &str = "membership.json";
const ACCOUNTS_FILE: &str = "accounts.json";
const TOKENS_DIR: &str = "tokens";
const SHORTCUT_ICONS: &str = "shortcuts";
const RUN_NOTE: &str = "running-game.json";

type SetupResult<T> = Result<T, Box<dyn std::error::Error>>;

fn manage_accounts_and_settings(
    app: &App,
    build: &Build,
    layout: &Layout,
) -> SetupResult<StartSettings> {
    let downloads = app.handle().clone();
    let auth = Auth::new(
        config::msa_client_id(),
        config::api_base_url(),
        build,
        system_vault(config::channel(), layout.data().join(TOKENS_DIR)),
        AccountsFile::at(layout.data().join(ACCOUNTS_FILE)),
        MembershipFile::at(layout.data().join(MEMBERSHIP_FILE)),
    )?
    .keeping_the_account_while(move || {
        downloads
            .try_state::<Installers>()
            .is_some_and(|installers| !installers.running().is_empty())
    });
    tauri::async_runtime::spawn(events::forward_known(
        app.handle().clone(),
        EventName::Membership,
        auth.membership_changes(),
    ));
    app.manage(auth);
    let settings = Arc::new(Settings::new(layout.settings()));
    app.manage(settings.clone());
    let game = Game::new(settings.clone(), app.path().app_log_dir()?)
        .noting_runs_at(layout.data().join(RUN_NOTE));
    app.manage(game);
    let start = tauri::async_runtime::block_on(settings.start_settings());
    plugins::set_verbose(start.verbose_logging);
    app.manage(PendingSetAside::new(start.set_aside.as_deref()));
    let note = CrashNote::in_folder(&layout.data());
    let crashed = note.take().unwrap_or_else(|error| {
        log::warn!("could not read whether the launcher crashed: {error}");
        None
    });
    if let Some(crash) = &crashed {
        log::warn!(
            "the launcher crashed {} time(s) since the last start, the last one: {}",
            crash.count,
            crash.message
        );
    }
    app.manage(PendingCrash::new(crashed));
    plugins::note_crashes(note);
    Ok(start)
}

/// The request this start came with, unless it is the start after an update: that one comes with the command line of the launcher it replaced, which served the request already.
fn request_of_this_start(
    app: &App,
    layout: &Layout,
    launch: Option<LaunchRequest>,
) -> Option<LaunchRequest> {
    let note = RestartNote::in_folder(&layout.data());
    let restarted = match &launch {
        Some(request) => note.take_for(request, seconds_now()),
        None => {
            if let Err(error) = note.clear() {
                log::warn!("could not remove the note of a restart: {error}");
            }
            false
        }
    };
    app.manage(note);
    let request = launch?;
    if !restarted {
        return Some(request);
    }
    app.state::<PendingLaunch>().forget(&request);
    log::info!(
        "launcher started again after an update, the shortcut to {} is not served again",
        request.instance
    );
    None
}

fn manage_instances_and_pages(
    app: &App,
    build: Build,
    root: PathBuf,
    layout: &Layout,
    parallel: ParallelDownloads,
) -> SetupResult<()> {
    let instances = Instances::new(&root, config::channel());
    app.manage(instances.clone());
    let app_host = AppHost {
        base_url: config::api_base_url().to_owned(),
        build,
        session: Arc::new(ManagedSession(app.handle().clone())),
    };
    let modrinth = Arc::new(Modrinth::new()?);
    let curseforge_key = Arc::new(CurseforgeKey::new(Arc::new(Keyring(
        KeyringStore::curseforge_key(),
    ))));
    let sites = PackSites {
        modrinth: Arc::clone(&modrinth),
        curseforge_key: Some(Arc::clone(&curseforge_key)),
    };
    let installers = Installers::new(root, instances, app_host, sites)?;
    installers.set_parallel_downloads(parallel);
    app.manage(installers);
    events::start(app.handle());
    app.manage(Servers::new(layout)?);
    app.manage(Screenshots::new(layout, recycle));
    app.manage(Saves::new(recycle));
    app.manage(Schematics::new(layout.shared(), layout.cache(), recycle));
    app.manage(Icons::new(layout.data().join(SHORTCUT_ICONS))?);
    app.manage(Skins::new(&layout.data(), &layout.cache()));
    app.manage(modrinth);
    app.manage(Changelogs::new());
    app.manage(Categories::new());
    app.manage(Searches::new());
    app.manage(mcp::asks(app.handle()));
    app.manage(curseforge_key);
    let mask = Mask::of_this_user();
    app.manage(LogShare::new(mask.clone())?);
    app.manage(mask);
    let (presence, showing) = Presence::new(config::discord_client_id());
    app.manage(presence);
    tauri::async_runtime::spawn(showing);
    let handle = app.handle().clone();
    tauri::async_runtime::spawn(async move {
        let settings = handle.state::<Arc<Settings>>();
        let stored = async { Ok::<_, Infallible>(settings.launcher_settings().await) };
        let _ = handle
            .state::<Presence>()
            .switch_after(stored, commands::presence::presence_setting)
            .await;
    });
    Ok(())
}

fn open_windows(
    app: &App,
    layout: &Layout,
    settings: WindowSettings,
    language: &Language,
    started_by_shortcut: bool,
) -> SetupResult<()> {
    let WindowSettings {
        interface_scale: scale,
        theme,
        system_window_frame: frame,
    } = settings;
    // Before the first window, which holds these files open: after it they could not be cleared.
    match launcher_install::clear_marked_webview(layout) {
        Ok(true) => log::info!("the web cache was cleared"),
        Ok(false) => {}
        Err(error) => log::warn!("the web cache could not be cleared: {error}"),
    }
    let windows = &app.config().app.windows;
    for window in windows.iter().filter(|window| !window.create) {
        let built = WebviewWindowBuilder::from_config(app.handle(), window)?
            .data_directory(layout.webview())
            .initialization_script(window::start_script(theme, frame, language))
            .decorations(frame)
            // Hidden until it is scaled and minimized, or it shows for a frame at the wrong size.
            .visible(false)
            .focused(!started_by_shortcut)
            .build()?;
        if let Err(error) = window::paint_theme(&built, theme) {
            log::warn!("could not colour the window: {error}");
        }
        let repaint = app.handle().clone();
        built.on_window_event(move |event| {
            if !matches!(event, tauri::WindowEvent::ThemeChanged(_)) {
                return;
            }
            let handle = repaint.clone();
            tauri::async_runtime::spawn(async move {
                let theme = handle.state::<Arc<Settings>>().theme().await;
                let Some(window) = window::main(&handle) else {
                    return;
                };
                if let Err(error) = window::paint_theme(&window, theme) {
                    log::warn!("could not colour the window: {error}");
                }
            });
        });
        #[cfg(translate)]
        {
            let closing = app.handle().clone();
            built.on_window_event(move |event| {
                if matches!(event, tauri::WindowEvent::Destroyed) {
                    window::close_translate(&closing);
                }
            });
        }
        match window::fit_scale(&built, scale) {
            Ok(true) => built.center()?,
            Ok(false) => {}
            Err(error) => log::warn!("could not scale the window: {error}"),
        }
        if started_by_shortcut {
            built.minimize()?;
        }
        built.show()?;
    }
    Ok(())
}

pub use mcp::{is_asked_for as is_asked_for_mcp, serve as serve_mcp};

#[expect(
    clippy::expect_used,
    reason = "the window cannot open, so the launcher has nothing to show the error in"
)]
pub fn run() {
    let startup = Startup::begin();
    plugins::log_panics();

    let build = Build {
        version: config::launcher_info().version.to_owned(),
        platform: config::platform(),
    };

    let mut builder = tauri::Builder::default()
        .plugin(plugins::log())
        .plugin(plugins::single_instance())
        .plugin(
            tauri_plugin_opener::Builder::new()
                .open_js_links_on_click(false)
                .build(),
        )
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init());
    builder = schemes::register(builder);
    if let Some(source) = config::update_source() {
        builder = builder.plugin(
            tauri_plugin_updater::Builder::new()
                .pubkey(source.public_key)
                .headers(build.headers())
                .build(),
        );
    }

    let launch = LaunchRequest::from_args(plugins::launch_args());

    builder
        .manage(startup)
        .manage(PendingUpdate::default())
        .manage(window::ClosedWhilePlaying::default())
        .manage(window::ClosedWhileWorking::default())
        .manage(UpdateProgress::default())
        .manage(RunningUpdate::default())
        .manage(Replacing::default())
        .manage(PendingLaunch::new(launch.clone()))
        .setup(move |app| {
            let root = app.path().app_local_data_dir()?;
            let layout = Layout::new(&root);
            let launched = request_of_this_start(app, &layout, launch);
            app.manage(ShortcutStart(launched.is_some()));
            let start = manage_accounts_and_settings(app, &build, &layout)?;
            let verbose = start.verbose_logging;
            // Before the instances and the window: until it counts, a second game or a change of the
            // instance could start under the one that still runs.
            let found = app.state::<Game>().find_run();
            manage_instances_and_pages(app, build, root, &layout, start.parallel_downloads)?;
            if let Some(found) = found {
                tauri::async_runtime::spawn(commands::game::follow_found(
                    app.handle().clone(),
                    found,
                ));
            }
            open_windows(
                app,
                &layout,
                start.window,
                &start.language,
                launched.is_some(),
            )?;
            app.state::<Startup>().window_shown();
            let info = config::launcher_info();
            log::info!(
                "launcher {} started on the {:?} channel, verbose logging {}",
                info.version,
                info.channel,
                if verbose { "on" } else { "off" }
            );
            if let Some(request) = &launched {
                log::info!("launcher started by a shortcut to {}", request.instance);
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            #[cfg(translate)]
            commands::translate::translate_open,
            #[cfg(translate)]
            commands::translate::translate_work,
            #[cfg(translate)]
            commands::translate::translate_work_keep,
            #[cfg(translate)]
            commands::translate::translate_file_open,
            #[cfg(translate)]
            commands::translate::translate_save,
            #[cfg(translate)]
            commands::translate::translate_saved_reveal,
            commands::launcher::launcher_info,
            commands::launcher::ai_client_configuration,
            commands::launcher::ai_client_asks,
            commands::launcher::ai_client_ask_answer,
            commands::launcher::crash_last_take,
            commands::launcher::apply_open,
            commands::launcher::link_open,
            commands::launcher::release_notes,
            commands::launcher::release_notes_seen,
            commands::launcher::log_frontend,
            commands::launcher::logs_open,
            commands::launcher::window_show,
            commands::launcher::window_hide_on_close,
            commands::troubleshooting::data_open,
            commands::troubleshooting::cache_usage,
            commands::troubleshooting::cache_clear,
            commands::troubleshooting::java_remove,
            commands::troubleshooting::diagnostics,
            commands::troubleshooting::diagnostics_save,
            commands::troubleshooting::launcher_log_share,
            commands::troubleshooting::launcher_settings_reset,
            commands::storage::storage_usage,
            commands::storage::logs_usage,
            commands::storage::unused_remove,
            commands::storage::logs_remove_old,
            commands::update::update_check,
            commands::update::update_at_start,
            commands::update::update_install,
            commands::update::update_download,
            commands::update::update_stop,
            commands::update::update_progress,
            commands::notices::notice_desktop,
            commands::auth::auth_restore,
            commands::auth::auth_sign_in,
            commands::auth::auth_step,
            commands::auth::auth_cancel_sign_in,
            commands::auth::auth_sign_out,
            commands::auth::auth_switch,
            commands::auth::auth_accounts,
            commands::auth::auth_ran_out,
            commands::curseforge::curseforge_key_status,
            commands::curseforge::curseforge_access,
            commands::curseforge::curseforge_key_set,
            commands::curseforge::curseforge_key_clear,
            commands::instances::instances_list,
            commands::instances::instance_of_pack,
            commands::instances::instance_folder_open,
            commands::instances::minecraft_versions,
            commands::instances::loader_versions,
            commands::instances::instance_create_custom,
            commands::instances::instance_duplicate_offer,
            commands::instances::instance_duplicate,
            commands::instances::instance_import_pack_file,
            commands::instances::pack_file_peek,
            commands::import::import_scan,
            commands::import::import_holdings,
            commands::import::import_sizes,
            commands::import::import_start,
            commands::import::import_carry,
            commands::packs::packs_list,
            commands::packs::pack_search,
            commands::packs::pack_count,
            commands::packs::pack_details,
            commands::packs::pack_versions,
            commands::packs::pack_newest,
            commands::packs::instance_add_pack_version,
            commands::packs::instance_pack_versions,
            commands::packs::pack_remove,
            commands::packs::pack_state,
            commands::packs::pack_releases,
            commands::install::install_start,
            commands::install::install_release,
            commands::install::install_newest,
            commands::install::install_repair,
            commands::install::install_cancel,
            commands::install::install_status,
            commands::downloads::downloads_running,
            commands::downloads::downloads_history,
            commands::downloads::downloads_forget,
            commands::downloads::downloads_dropped,
            commands::content::instance_contents,
            commands::content::content_switch,
            commands::content::content_updates,
            commands::content::content_update,
            commands::content::content_search,
            commands::content::content_count,
            commands::content::content_categories,
            commands::content::content_filters,
            commands::content::content_plan_newest,
            commands::content::content_plan,
            commands::content::content_folder_open,
            commands::content::content_details,
            commands::content::content_versions,
            commands::content::content_changelog,
            commands::content::content_install,
            commands::content::content_import_plan,
            commands::content::content_import,
            commands::content::content_remove_plan,
            commands::content::content_remove,
            commands::game::game_start,
            commands::game::game_status,
            commands::game::game_running,
            commands::game::game_stop,
            commands::game::game_last_played,
            commands::game::game_playtime,
            commands::game::log_share,
            commands::settings::settings_set_aside_take,
            commands::settings::launcher_settings_get,
            commands::settings::launcher_settings_save,
            commands::settings::launcher_overrides_get,
            commands::settings::options_get,
            commands::settings::options_save,
            commands::settings::view_opening_get,
            commands::settings::view_last_set,
            commands::presence::presence_page,
            commands::presence::presence_leave,
            commands::servers::servers_list,
            commands::servers::server_check,
            commands::servers::server_star,
            commands::skins::skins_saved,
            commands::skins::skins_offered,
            commands::skins::skin_add,
            commands::skins::skin_of_player,
            commands::skins::skin_rename,
            commands::skins::skin_remove,
            commands::skins::skin_keep,
            commands::skins::skin_export,
            commands::skins::skin_wear,
            commands::screenshots::screenshots_list,
            commands::screenshots::screenshot_delete,
            commands::screenshots::screenshot_copy,
            commands::screenshots::screenshot_save,
            commands::screenshots::screenshot_reveal,
            commands::screenshots::video_save,
            commands::screenshots::video_reveal,
            commands::screenshots::screenshots_folder_open,
            commands::saves::saves_list,
            commands::saves::saves_sizes,
            commands::saves::saves_backups,
            commands::saves::save_back_up,
            commands::saves::save_restore,
            commands::saves::save_duplicate,
            commands::saves::save_rename,
            commands::saves::save_delete,
            commands::saves::save_backup_delete,
            commands::saves::save_folder_open,
            commands::saves::save_backup_reveal,
            commands::saves::saves_folder_open,
            commands::schematics::schematics_list,
            commands::schematics::schematics_shown,
            commands::schematics::schematic_view,
            commands::schematics::schematic_blocks,
            commands::schematics::schematic_block_icons,
            commands::schematics::schematic_save,
            commands::schematics::schematic_materials_export,
            commands::schematics::schematic_thumbnail_keep,
            commands::schematics::schematic_atlas,
            commands::schematics::schematic_mesh_data,
            commands::schematics::schematics_import,
            commands::schematics::schematic_delete,
            commands::schematics::schematic_reveal,
            commands::schematics::schematics_folder_open,
            commands::shortcuts::launch_request_take,
            commands::shortcuts::shortcut_create
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
