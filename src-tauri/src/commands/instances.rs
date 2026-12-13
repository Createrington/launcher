use std::{path::Path, sync::Arc};

use launcher_api::ProjectSource;
use launcher_content::Modrinth;
use launcher_core::startup::Startup;
use launcher_game::{Game, Settings};
use launcher_install::{
    DuplicateOffer, InstallError, InstallFailure, Installers, Instance, InstanceId,
    InstanceProject, Instances, LoaderKind, LoaderVersion, PackFilePreview,
};
use launcher_saves::{Saves, SavesError};
use tauri::{AppHandle, State};

use super::site_of;
use crate::{error::OpenFailure, open};

#[tauri::command]
pub(crate) async fn instances_list(
    instances: State<'_, Instances>,
    startup: State<'_, Startup>,
) -> Result<Vec<Instance>, InstallFailure> {
    let listed = instances.list().await?;
    startup.instances_listed();
    Ok(listed)
}

#[tauri::command]
pub(crate) async fn instance_folder_open(
    instance: InstanceId,
    app: AppHandle,
    instances: State<'_, Instances>,
) -> Result<(), OpenFailure> {
    let instance = instances.find(&instance).await?;
    let folder = instance.folder();
    Ok(open::folder(&app, folder.to_path_buf())?)
}

#[tauri::command]
pub(crate) async fn instance_of_pack(
    slug: String,
    name: String,
    project: Option<InstanceProject>,
    instances: State<'_, Instances>,
) -> Result<Instance, InstallFailure> {
    Ok(instances.of_pack(&slug, &name, project).await?)
}

#[tauri::command]
pub(crate) async fn minecraft_versions(
    installers: State<'_, Installers>,
) -> Result<Vec<String>, InstallFailure> {
    Ok(installers.minecraft_versions().await?)
}

#[tauri::command]
pub(crate) async fn loader_versions(
    loader: LoaderKind,
    minecraft_version: String,
    installers: State<'_, Installers>,
) -> Result<Vec<LoaderVersion>, InstallFailure> {
    Ok(installers
        .loader_versions(loader, &minecraft_version)
        .await?)
}

#[tauri::command]
pub(crate) async fn instance_create_custom(
    name: String,
    minecraft_version: String,
    loader: Option<String>,
    installers: State<'_, Installers>,
    settings: State<'_, Arc<Settings>>,
) -> Result<Instance, InstallFailure> {
    let instance = installers
        .create_custom(&name, &minecraft_version, loader.as_deref())
        .await?;
    settings.manage_content(&instance).await;
    Ok(instance)
}

#[tauri::command]
pub(crate) async fn instance_duplicate_offer(
    instance: InstanceId,
    instances: State<'_, Instances>,
    installers: State<'_, Installers>,
) -> Result<DuplicateOffer, InstallFailure> {
    let instance = instances.find(&instance).await?;
    Ok(installers.duplicate_offer(&instance).await?)
}

#[tauri::command]
pub(crate) async fn instance_duplicate(
    instance: InstanceId,
    name: String,
    worlds: bool,
    instances: State<'_, Instances>,
    installers: State<'_, Installers>,
    game: State<'_, Game>,
    saves: State<'_, Saves>,
) -> Result<Instance, InstallFailure> {
    let original = game.instance_if_not_running(&instance, &instances).await?;
    let _worlds = saves
        .hold(&original, || game.is_running(&instance))
        .map_err(|error| match error {
            SavesError::GameRunning => InstallError::GameRunning,
            SavesError::Busy => InstallError::WorldsChanging,
            other => InstallError::Disk(std::io::Error::other(other)),
        })?;
    Ok(installers.duplicate(&original, &name, worlds).await?)
}

#[tauri::command]
pub(crate) async fn instance_import_pack_file(
    path: String,
    app: AppHandle,
    installers: State<'_, Installers>,
    modrinth: State<'_, Arc<Modrinth>>,
) -> Result<Instance, InstallFailure> {
    let curseforge = site_of(&app, ProjectSource::Curseforge)?;
    Ok(installers
        .catalog()
        .import_pack_file(Path::new(&path), modrinth.inner().as_ref(), &curseforge)
        .await?)
}

#[tauri::command]
pub(crate) async fn pack_file_peek(
    path: String,
    installers: State<'_, Installers>,
) -> Result<PackFilePreview, InstallFailure> {
    Ok(installers
        .catalog()
        .peek_pack_file(Path::new(&path))
        .await?)
}
