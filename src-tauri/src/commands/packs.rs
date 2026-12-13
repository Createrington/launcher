use launcher_api::{ContentFile, ContentFilters, ContentLoader, PackOffer, ProjectSource};
use launcher_auth::{Auth, PackReleases};
use launcher_content::ProjectDetails;
use launcher_game::Game;
use launcher_install::{
    InstallError, InstallFailure, Installers, Instance, InstanceId, Instances, PackHits, PackState,
    PackVersions,
};
use tauri::{AppHandle, State};

use super::{page_of, remove_instance, site_of};

#[tauri::command]
pub(crate) async fn packs_list(auth: State<'_, Auth>) -> Result<Vec<PackOffer>, InstallFailure> {
    Ok(auth.packs().await.map_err(InstallError::from)?)
}

#[tauri::command]
pub(crate) async fn pack_search(
    source: ProjectSource,
    text: String,
    filters: ContentFilters,
    page: u32,
    app: AppHandle,
    installers: State<'_, Installers>,
) -> Result<PackHits, InstallFailure> {
    let site = site_of(&app, source)?;
    Ok(installers
        .catalog()
        .search_packs(&site, &text, filters, page_of(page))
        .await?)
}

#[tauri::command]
pub(crate) async fn pack_count(
    source: ProjectSource,
    text: String,
    filters: ContentFilters,
    app: AppHandle,
    installers: State<'_, Installers>,
) -> Result<u32, InstallFailure> {
    let site = site_of(&app, source)?;
    Ok(installers
        .catalog()
        .count_packs(&site, &text, filters)
        .await?)
}

#[tauri::command]
pub(crate) async fn pack_details(
    source: ProjectSource,
    project_id: String,
    app: AppHandle,
    installers: State<'_, Installers>,
) -> Result<ProjectDetails, InstallFailure> {
    let site = site_of(&app, source)?;
    Ok(installers
        .catalog()
        .pack_details(&site, &project_id)
        .await?)
}

#[tauri::command]
pub(crate) async fn pack_versions(
    source: ProjectSource,
    project_id: String,
    page: u32,
    app: AppHandle,
    installers: State<'_, Installers>,
) -> Result<PackVersions, InstallFailure> {
    let site = site_of(&app, source)?;
    Ok(installers
        .catalog()
        .pack_versions(&site, &project_id, page_of(page))
        .await?)
}

#[tauri::command]
pub(crate) async fn pack_newest(
    source: ProjectSource,
    project_id: String,
    loader: Option<ContentLoader>,
    minecraft_version: Option<String>,
    app: AppHandle,
    installers: State<'_, Installers>,
) -> Result<ContentFile, InstallFailure> {
    let site = site_of(&app, source)?;
    Ok(installers
        .catalog()
        .pack_newest(&site, &project_id, loader, minecraft_version)
        .await?)
}

#[tauri::command]
pub(crate) async fn instance_add_pack_version(
    source: ProjectSource,
    version_id: String,
    app: AppHandle,
    installers: State<'_, Installers>,
) -> Result<Instance, InstallFailure> {
    let site = site_of(&app, source)?;
    Ok(installers
        .catalog()
        .add_pack_version(&site, &version_id)
        .await?)
}

#[tauri::command]
pub(crate) async fn instance_pack_versions(
    instance: InstanceId,
    page: u32,
    auth: State<'_, Auth>,
    instances: State<'_, Instances>,
    installers: State<'_, Installers>,
) -> Result<PackVersions, InstallFailure> {
    let instance = instances.find(&instance).await?;
    Ok(installers
        .of(&instance)
        .versions()
        .pack_versions(auth.inner(), page_of(page))
        .await?)
}

#[tauri::command]
pub(crate) async fn pack_remove(
    instance: InstanceId,
    app: AppHandle,
    instances: State<'_, Instances>,
    game: State<'_, Game>,
) -> Result<(), InstallFailure> {
    let instance = game.instance_if_not_running(&instance, &instances).await?;
    Ok(remove_instance(&instance, &app).await?)
}

#[tauri::command]
pub(crate) async fn pack_state(
    instance: InstanceId,
    ask_app: bool,
    auth: State<'_, Auth>,
    instances: State<'_, Instances>,
    installers: State<'_, Installers>,
) -> Result<PackState, InstallFailure> {
    let installer = installers.of(&instances.find(&instance).await?);
    let versions = installer.versions();
    if !ask_app {
        return Ok(versions.installed_state().await?);
    }
    Ok(versions.pack_state(auth.inner()).await?)
}

#[tauri::command]
pub(crate) async fn pack_releases(
    instance: InstanceId,
    page: u32,
    limit: u32,
    auth: State<'_, Auth>,
    instances: State<'_, Instances>,
) -> Result<PackReleases, InstallFailure> {
    let instance = instances.find(&instance).await?;
    let slug = instance.pack_slug().ok_or(InstallError::NoPack)?;
    Ok(auth
        .pack_releases(slug, page, limit)
        .await
        .map_err(InstallError::from)?)
}
