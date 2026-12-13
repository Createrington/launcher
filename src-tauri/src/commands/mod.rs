pub(crate) mod auth;
pub(crate) mod content;
pub(crate) mod curseforge;
pub(crate) mod downloads;
pub(crate) mod game;
pub(crate) mod import;
pub(crate) mod install;
pub(crate) mod instances;
pub(crate) mod launcher;
pub(crate) mod notices;
pub(crate) mod packs;
pub(crate) mod presence;
pub(crate) mod saves;
pub(crate) mod schematics;
pub(crate) mod screenshots;
pub(crate) mod servers;
pub(crate) mod settings;
pub(crate) mod shortcuts;
pub(crate) mod skins;
pub(crate) mod storage;
#[cfg(translate)]
pub(crate) mod translate;
pub(crate) mod troubleshooting;
pub(crate) mod update;

use std::sync::Arc;

use launcher_api::{ContentPage, ProjectSource, CONTENT_PAGE_SIZE};
use launcher_auth::Auth;
use launcher_content::{Curseforge, CurseforgeKey, Modrinth, Remembering, Searches, Site};
use launcher_game::{Game, GameError};
use launcher_install::{InstallError, Installers, Instance, InstanceId, Instances};
use launcher_saves::Saves;
use launcher_shortcuts::Icons;
use tauri::{AppHandle, Manager};

/// Whether the launcher is at something of an instance or a world that its end would cut off: a run of an instance, or a change of a world.
pub(crate) fn is_work_on(app: &AppHandle) -> bool {
    app.state::<Installers>().is_any_run_on() || app.state::<Saves>().is_any_changing()
}

async fn remove_instance(instance: &Instance, app: &AppHandle) -> Result<(), InstallError> {
    app.state::<Installers>().remove(instance).await?;
    app.state::<Game>().remove_logs(instance).await;
    if let Err(error) = app.state::<Icons>().forget(&instance.id.to_string()).await {
        log::warn!("the shortcut icon of {} stays: {error}", instance.id);
    }
    tidy_shared(app);
    Ok(())
}

async fn remove_replaced(
    replaced: Option<&InstanceId>,
    app: &AppHandle,
) -> Result<(), InstallError> {
    let Some(id) = replaced else {
        return Ok(());
    };
    let removed = async {
        let instance = app
            .state::<Game>()
            .instance_if_not_running(id, &app.state::<Instances>())
            .await?;
        remove_instance(&instance, app).await
    };
    match removed.await {
        Ok(()) => {
            log::info!("removed the instance {id}, which an import replaced");
            Ok(())
        }
        Err(InstallError::UnknownInstance) => Ok(()),
        Err(error) => {
            log::warn!("the instance {id} an import replaced stays: {error}");
            Err(InstallError::ReplacedStays(Box::new(error)))
        }
    }
}

fn tidy_shared(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let installers = app.state::<Installers>();
        let game = app.state::<Game>();
        let _ = installers.tidy_shared(|| game.is_any_running()).await;
    });
}

async fn usable_instance(id: &InstanceId, instances: &Instances) -> Result<Instance, GameError> {
    let instance = instances.find(id).await?;
    instance.usable()?;
    Ok(instance)
}

fn site_of(
    app: &AppHandle,
    source: ProjectSource,
) -> Result<Remembering<'_, Site<'_, &Auth>>, InstallError> {
    let site = match source {
        ProjectSource::Curseforge => Site::Curseforge(Curseforge::with_key(
            app.state::<Auth>().inner(),
            app.state::<Arc<CurseforgeKey>>().inner().clone(),
        )),
        ProjectSource::Modrinth => Site::Modrinth(app.state::<Arc<Modrinth>>().inner().as_ref()),
        other @ ProjectSource::Other(_) => return Err(InstallError::ContentNotFound(other)),
    };
    Ok(app.state::<Searches>().inner().remembering(site))
}

fn page_of(page: u32) -> ContentPage {
    ContentPage {
        page,
        limit: CONTENT_PAGE_SIZE,
    }
}
