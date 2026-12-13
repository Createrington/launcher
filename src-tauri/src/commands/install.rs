use launcher_auth::Auth;
use launcher_game::Game;
use launcher_install::{
    InstallError, InstallFailure, InstallOutcome, InstallStatus, Installers, InstanceId, Instances,
};
use tauri::{AppHandle, State};

use super::{remove_replaced, tidy_shared};
use crate::notify::{self, Purpose};

async fn with_replaced_removed(mut outcome: InstallOutcome, app: &AppHandle) -> InstallOutcome {
    let removed = remove_replaced(outcome.replaces_instance.as_ref(), app).await;
    outcome.instance_stays = removed.err().map(|stays| stays.to_string());
    outcome
}

#[tauri::command]
pub(crate) async fn install_start(
    instance: InstanceId,
    notify: bool,
    app: AppHandle,
    auth: State<'_, Auth>,
    instances: State<'_, Instances>,
    installers: State<'_, Installers>,
    game: State<'_, Game>,
) -> Result<InstallOutcome, InstallFailure> {
    let instance = game.instance_if_not_running(&instance, &instances).await?;
    let result = installers
        .of(&instance)
        .modpack()
        .install(auth.inner())
        .await;
    if notify {
        notify::install_done(&app, &instance.name, Purpose::Install, &result).await;
    }
    let outcome = result?;
    tidy_shared(&app);
    Ok(with_replaced_removed(outcome, &app).await)
}

#[tauri::command]
pub(crate) async fn install_release(
    instance: InstanceId,
    version: String,
    app: AppHandle,
    auth: State<'_, Auth>,
    instances: State<'_, Instances>,
    installers: State<'_, Installers>,
    game: State<'_, Game>,
) -> Result<InstallOutcome, InstallFailure> {
    let instance = game.instance_if_not_running(&instance, &instances).await?;
    let installer = installers.of(&instance);
    let result = installer
        .modpack()
        .install_release(auth.inner(), &version)
        .await;
    notify::install_done(&app, &instance.name, Purpose::Install, &result).await;
    let outcome = result?;
    tidy_shared(&app);
    Ok(with_replaced_removed(outcome, &app).await)
}

#[tauri::command]
pub(crate) async fn install_newest(
    instance: InstanceId,
    app: AppHandle,
    auth: State<'_, Auth>,
    instances: State<'_, Instances>,
    installers: State<'_, Installers>,
    game: State<'_, Game>,
) -> Result<InstallOutcome, InstallFailure> {
    let instance = game.instance_if_not_running(&instance, &instances).await?;
    let result = installers
        .of(&instance)
        .modpack()
        .install_newest(auth.inner())
        .await;
    notify::install_done(&app, &instance.name, Purpose::Install, &result).await;
    let outcome = result?;
    tidy_shared(&app);
    Ok(with_replaced_removed(outcome, &app).await)
}

#[tauri::command]
pub(crate) async fn install_repair(
    instance: InstanceId,
    app: AppHandle,
    auth: State<'_, Auth>,
    instances: State<'_, Instances>,
    installers: State<'_, Installers>,
    game: State<'_, Game>,
) -> Result<InstallOutcome, InstallFailure> {
    let instance = game.instance_if_none_running(&instance, &instances).await?;
    let no_game = || match game.is_any_running() {
        true => Err(InstallError::GameRunning),
        false => Ok(()),
    };
    let result = installers
        .of(&instance)
        .modpack()
        .repair_when(auth.inner(), no_game)
        .await;
    notify::install_done(&app, &instance.name, Purpose::Repair, &result).await;
    Ok(result?)
}

#[tauri::command]
pub(crate) fn install_cancel(instance: InstanceId, installers: State<'_, Installers>) -> bool {
    installers.cancel(&instance)
}

#[tauri::command]
pub(crate) fn install_status(
    instance: InstanceId,
    installers: State<'_, Installers>,
) -> InstallStatus {
    installers.status(&instance)
}
