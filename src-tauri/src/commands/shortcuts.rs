use std::{
    path::PathBuf,
    sync::{Mutex, PoisonError},
};

use launcher_core::launch::LaunchRequest;
use launcher_game::Target;
use launcher_install::{InstanceId, Instances};
use launcher_saves::Saves;
use launcher_shortcuts::{Icons, Shortcut, ShortcutFailure, EXTENSION};
use tauri::{AppHandle, Manager, State};
use tauri_plugin_dialog::DialogExt;
use tokio::sync::oneshot;

use crate::{
    events::{self, EventName},
    window,
};

pub(crate) struct PendingLaunch(Mutex<Option<LaunchRequest>>);

impl PendingLaunch {
    pub(crate) fn new(request: Option<LaunchRequest>) -> Self {
        Self(Mutex::new(request))
    }

    pub(crate) fn put(&self, request: LaunchRequest) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(request);
    }

    fn take(&self) -> Option<LaunchRequest> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).take()
    }

    /// Drops `request` when it is the one that waits, and leaves another one.
    pub(crate) fn forget(&self, request: &LaunchRequest) {
        let mut pending = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if pending.as_ref() == Some(request) {
            *pending = None;
        }
    }
}

/// Hands the window a request to start an instance, which it starts as its Play button does. Without a window that hears it, the window is brought up and takes the request then.
pub(crate) fn launch_through_window(app: &AppHandle, request: LaunchRequest) {
    app.state::<PendingLaunch>().put(request);
    if !events::tell(app, EventName::LaunchRequest, ()) {
        window::show_main(app);
    }
}

#[tauri::command]
pub(crate) fn launch_request_take(pending: State<'_, PendingLaunch>) -> Option<LaunchRequest> {
    pending.take()
}

async fn pick_place(app: &AppHandle, name: &str) -> Option<PathBuf> {
    let extension = EXTENSION?;
    let file_name = launcher_shortcuts::file_name(name)?;
    let mut dialog = app
        .dialog()
        .file()
        .set_title("Create shortcut")
        .set_file_name(file_name)
        .add_filter("Shortcut", &[extension]);
    if let Ok(desktop) = app.path().desktop_dir() {
        dialog = dialog.set_directory(desktop);
    }
    if let Some(main) = window::main(app) {
        dialog = dialog.set_parent(&main);
    }
    let (sender, receiver) = oneshot::channel();
    dialog.save_file(move |picked| {
        let _ = sender.send(picked);
    });
    receiver.await.ok()??.into_path().ok()
}

#[cfg(target_os = "linux")]
const BUNDLED_ICON: Option<&[u8]> = Some(include_bytes!("../../icons/icon.png"));
#[cfg(not(target_os = "linux"))]
const BUNDLED_ICON: Option<&[u8]> = None;

#[tauri::command]
pub(crate) async fn shortcut_create(
    instance: InstanceId,
    server: Option<String>,
    world: Option<String>,
    name: String,
    app: AppHandle,
    instances: State<'_, Instances>,
) -> Result<Option<String>, ShortcutFailure> {
    let found = instances.find(&instance).await?;
    found.usable()?;
    let target = Target::checked(&found, server, world, &app.state::<Saves>()).await?;
    let program = launcher_shortcuts::program()?;
    let Some(path) = pick_place(&app, &name).await else {
        return Ok(None);
    };
    let icon = app.state::<Icons>().icon_for(&found, BUNDLED_ICON).await;
    let shortcut = Shortcut::to(&found, target.as_ref(), &name, program, icon);
    Ok(Some(launcher_shortcuts::write(shortcut, path).await?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn to(instance: &str) -> LaunchRequest {
        LaunchRequest {
            instance: instance.into(),
            server: None,
            world: None,
        }
    }

    #[test]
    fn forgets_the_request_that_waits_and_leaves_another_one() {
        let pending = PendingLaunch::new(Some(to("abc")));

        pending.forget(&to("other"));
        assert_eq!(pending.take(), Some(to("abc")));

        pending.put(to("abc"));
        pending.forget(&to("abc"));
        assert_eq!(pending.take(), None);
    }
}
