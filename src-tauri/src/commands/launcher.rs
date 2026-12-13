use std::sync::{Mutex, PoisonError};

use launcher_core::{
    config::{self, LauncherInfo},
    crash::LastCrash,
    link,
    notes::{self, ReleaseNotes},
};
use launcher_game::{Mask, UiReport};
use launcher_mcp::{Asks, ClientAsk};
use tauri::{AppHandle, Manager, State};
use tauri_plugin_opener::OpenerExt;

use crate::{
    error::{ShellError, ShellFailure},
    mcp, open, window,
};

pub(crate) struct PendingCrash(Mutex<Option<LastCrash>>);

impl PendingCrash {
    pub(crate) fn new(crash: Option<LastCrash>) -> Self {
        Self(Mutex::new(crash))
    }
}

/// The questions AI clients have for the player that wait for an answer, the oldest first.
#[tauri::command]
pub(crate) fn ai_client_asks(asks: State<'_, Asks>) -> Vec<ClientAsk> {
    asks.waiting()
}

#[tauri::command]
pub(crate) fn ai_client_ask_answer(asks: State<'_, Asks>, id: u32, allowed: bool) {
    asks.answer(id, allowed);
}

#[tauri::command]
pub(crate) fn crash_last_take(pending: State<'_, PendingCrash>) -> Option<LastCrash> {
    pending
        .0
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take()
}

#[tauri::command]
pub(crate) fn launcher_info() -> LauncherInfo {
    config::launcher_info()
}

/// `None` when the launcher cannot tell where its own program lies.
#[tauri::command]
pub(crate) fn ai_client_configuration() -> Option<String> {
    mcp::configuration()
        .inspect_err(|error| {
            log::warn!("the configuration for an AI client cannot be told: {error}");
        })
        .ok()
}

#[tauri::command]
pub(crate) fn apply_open(app: AppHandle) -> Result<(), ShellFailure> {
    app.opener()
        .open_url(config::apply_url(), None::<&str>)
        .map_err(ShellError::browser)?;
    Ok(())
}

#[tauri::command]
pub(crate) fn link_open(app: AppHandle, url: String) -> Result<(), ShellFailure> {
    if !link::is_web_link(&url) {
        return Err(ShellError::NotAWebLink.into());
    }
    app.opener()
        .open_url(&url, None::<&str>)
        .map_err(ShellError::browser)?;
    Ok(())
}

#[tauri::command]
pub(crate) async fn release_notes(app: AppHandle) -> Result<ReleaseNotes, ShellFailure> {
    let dir = window::layout(&app).map_err(ShellError::from)?.data();
    let load = move || notes::load(&dir, config::launcher_info().version);
    let loaded = tauri::async_runtime::spawn_blocking(load)
        .await
        .map_err(ShellError::from)?;
    Ok(loaded)
}

#[tauri::command]
pub(crate) async fn release_notes_seen(app: AppHandle) -> Result<(), ShellFailure> {
    let dir = window::layout(&app).map_err(ShellError::from)?.data();
    let mark = move || notes::mark_seen(&dir, config::launcher_info().version);
    tauri::async_runtime::spawn_blocking(mark)
        .await
        .map_err(ShellError::from)?
        .map_err(ShellError::Notes)?;
    Ok(())
}

#[tauri::command]
pub(crate) fn window_show(app: AppHandle) {
    window::show_main(&app);
}

// Async although it awaits nothing: on the main thread it would wait for a lock whose holder
// waits for the main thread, and the launcher would freeze.
#[tauri::command]
pub(crate) async fn window_hide_on_close(app: AppHandle) -> bool {
    window::hide_on_close(&app)
}

#[tauri::command]
pub(crate) fn log_frontend(mask: State<'_, Mask>, report: UiReport) {
    report.write(&mask);
}

#[tauri::command]
pub(crate) fn logs_open(app: AppHandle) -> Result<(), ShellFailure> {
    let folder = app.path().app_log_dir().map_err(ShellError::from)?;
    Ok(open::folder(&app, folder)?)
}
