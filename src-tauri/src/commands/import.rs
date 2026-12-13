use std::{io, sync::Arc};

use launcher_api::PackOffer;
use launcher_auth::Auth;
use launcher_game::{Game, Settings};
use launcher_import::{
    Found, Holding, ImportError, ImportFailure, Kind, KindSize, Launcher, Own, Roots, Scan, Started,
};
use launcher_install::{InstallError, Installers, InstanceId, Instances};
use tauri::{AppHandle, Manager, State};

use super::{remove_replaced, site_of};

fn roots(launcher: Launcher) -> Result<Roots, ImportError> {
    Roots::of_user().ok_or_else(|| ImportError::Unreadable {
        launcher,
        source: io::Error::other("the user's folders are not known"),
    })
}

async fn offers(auth: &Auth) -> Vec<PackOffer> {
    auth.packs().await.unwrap_or_else(|error| {
        log::warn!("the app's packs are not known, an import asks about none of them: {error}");
        Vec::new()
    })
}

async fn found(launcher: Launcher, folder: &str) -> Result<Found, ImportError> {
    launcher_import::find(&roots(launcher)?, launcher, folder, None).await
}

async fn found_with_existing(
    launcher: Launcher,
    folder: &str,
    app: &AppHandle,
) -> Result<Found, ImportError> {
    let offers = offers(app.state::<Auth>().inner()).await;
    let own = Own {
        offers: &offers,
        instances: &app.state::<Instances>(),
    };
    launcher_import::find(&roots(launcher)?, launcher, folder, Some(own)).await
}

#[tauri::command]
pub(crate) async fn import_scan(
    launcher: Launcher,
    auth: State<'_, Auth>,
    instances: State<'_, Instances>,
) -> Result<Scan, ImportFailure> {
    let offers = offers(&auth).await;
    let own = Own {
        offers: &offers,
        instances: &instances,
    };
    Ok(launcher_import::scan(&roots(launcher)?, launcher, Some(own)).await?)
}

#[tauri::command]
pub(crate) async fn import_holdings(
    launcher: Launcher,
    folder: String,
) -> Result<Vec<Holding>, ImportFailure> {
    let found = found(launcher, &folder).await?;
    Ok(launcher_import::holdings(&found).await?)
}

#[tauri::command]
pub(crate) async fn import_sizes(
    launcher: Launcher,
    folder: String,
) -> Result<Vec<KindSize>, ImportFailure> {
    let found = found(launcher, &folder).await?;
    Ok(launcher_import::sizes(&found).await?)
}

#[tauri::command]
pub(crate) async fn import_start(
    launcher: Launcher,
    folder: String,
    kinds: Vec<Kind>,
    replaces: Option<InstanceId>,
    app: AppHandle,
    installers: State<'_, Installers>,
    game: State<'_, Game>,
) -> Result<Started, ImportFailure> {
    if game.is_any_running() {
        return Err(InstallError::GameRunning.into());
    }
    let found = found_with_existing(launcher, &folder, &app).await?;
    let site = |source| site_of(&app, source);
    let started =
        launcher_import::start(&installers, &found, &kinds, replaces.as_ref(), site).await?;
    if let Some(memory_mb) = found.memory_mb.filter(|_| kinds.contains(&Kind::Memory)) {
        if let Err(error) = app
            .state::<Arc<Settings>>()
            .set_custom_memory(&started.instance, Some(memory_mb))
            .await
        {
            log::warn!("the memory setting did not come along: {error}");
        }
    }
    Ok(started)
}

#[tauri::command]
pub(crate) async fn import_carry(
    instance: InstanceId,
    app: AppHandle,
    instances: State<'_, Instances>,
    installers: State<'_, Installers>,
    game: State<'_, Game>,
) -> Result<(), ImportFailure> {
    let instance = game.instance_if_not_running(&instance, &instances).await?;
    let replaced = installers.of(&instance).carrying().run().await?;
    Ok(remove_replaced(replaced.as_ref(), &app).await?)
}
