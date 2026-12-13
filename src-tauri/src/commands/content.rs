use std::sync::Arc;

use launcher_api::{ContentCategory, ContentFilters, ContentKind, PackFolder, ProjectSource};
use launcher_auth::Auth;
use launcher_content::{
    Categories, Changelogs, Curseforge, CurseforgeKey, FiltersOffered, Modrinth, ProjectDetails,
};
use launcher_game::{Game, Settings};
use launcher_install::{
    ContentHits, ContentInstalled, ContentItem, ContentPlan, ContentUpdateRows, ContentVersions,
    ImportFile, InstallError, InstallFailure, Installers, InstanceId, Instances, RemovePlan,
};
use serde::Serialize;
use tauri::{AppHandle, Manager, State};

use super::{page_of, site_of};
use crate::{error::OpenFailure, open, schemes::logo};

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub(crate) struct ContentRow {
    #[serde(flatten)]
    item: ContentItem,
    logo_url: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub(crate) struct ContentRows {
    items: Vec<ContentRow>,
    stale: bool,
}

#[tauri::command]
pub(crate) async fn instance_contents(
    instance: InstanceId,
    refresh: bool,
    auth: State<'_, Auth>,
    instances: State<'_, Instances>,
    installers: State<'_, Installers>,
    modrinth: State<'_, Arc<Modrinth>>,
    key: State<'_, Arc<CurseforgeKey>>,
) -> Result<ContentRows, InstallFailure> {
    let found = instances.find(&instance).await?;
    let curseforge = Curseforge::with_key(auth.inner(), key.inner().clone());
    let contents = installers
        .of(&found)
        .listing()
        .contents(
            auth.inner(),
            modrinth.inner().as_ref(),
            &curseforge,
            refresh,
        )
        .await?;
    Ok(ContentRows {
        stale: contents.stale,
        items: contents
            .items
            .into_iter()
            .map(|item| ContentRow {
                logo_url: logo::url(&instance, &item),
                item,
            })
            .collect(),
    })
}

#[tauri::command]
pub(crate) async fn content_switch(
    instance: InstanceId,
    path: String,
    enabled: bool,
    app: AppHandle,
    installers: State<'_, Installers>,
) -> Result<(), InstallFailure> {
    let instance = app
        .state::<Game>()
        .instance_if_content_may_change(&instance, &app.state::<Instances>())
        .await?;
    Ok(installers
        .of(&instance)
        .manage()
        .content_switch(&path, enabled)
        .await?)
}

#[tauri::command]
pub(crate) async fn content_updates(
    instance: InstanceId,
    refresh: bool,
    app: AppHandle,
) -> Result<ContentUpdateRows, InstallFailure> {
    let instance = app.state::<Instances>().find(&instance).await?;
    let installer = app.state::<Installers>().of(&instance);
    let key = app.state::<Arc<CurseforgeKey>>().inner().clone();
    let curseforge = Curseforge::with_key(app.state::<Auth>().inner(), key);
    let level = app.state::<Arc<Settings>>().release_level().await;
    let modrinth = app.state::<Arc<Modrinth>>().inner().clone();
    Ok(installer
        .manage()
        .content_updates_of_both(&curseforge, modrinth.as_ref(), refresh, level)
        .await?)
}

#[tauri::command]
pub(crate) async fn content_search(
    instance: InstanceId,
    source: ProjectSource,
    kind: ContentKind,
    text: String,
    filters: ContentFilters,
    page: u32,
    app: AppHandle,
) -> Result<ContentHits, InstallFailure> {
    let instance = app.state::<Instances>().find(&instance).await?;
    let installer = app.state::<Installers>().of(&instance);
    let site = site_of(&app, source)?;
    Ok(installer
        .manage()
        .content_search(&site, kind, &text, filters, page_of(page))
        .await?)
}

#[tauri::command]
pub(crate) async fn content_count(
    instance: InstanceId,
    source: ProjectSource,
    kind: ContentKind,
    text: String,
    filters: ContentFilters,
    app: AppHandle,
) -> Result<u32, InstallFailure> {
    let instance = app.state::<Instances>().find(&instance).await?;
    let installer = app.state::<Installers>().of(&instance);
    let site = site_of(&app, source)?;
    Ok(installer
        .manage()
        .content_count(&site, kind, &text, filters)
        .await?)
}

#[tauri::command]
pub(crate) async fn content_categories(
    source: ProjectSource,
    kind: ContentKind,
    app: AppHandle,
    categories: State<'_, Categories>,
) -> Result<Vec<ContentCategory>, InstallFailure> {
    let site = site_of(&app, source)?;
    let found = categories
        .get(&site, &kind)
        .await
        .map_err(InstallError::from)?;
    Ok(found)
}

#[tauri::command]
pub(crate) fn content_filters(source: ProjectSource, kind: ContentKind) -> FiltersOffered {
    FiltersOffered::of(&source, &kind)
}

#[tauri::command]
pub(crate) async fn content_plan_newest(
    instance: InstanceId,
    source: ProjectSource,
    project_id: String,
    app: AppHandle,
) -> Result<ContentPlan, InstallFailure> {
    let instance = app.state::<Instances>().find(&instance).await?;
    let installer = app.state::<Installers>().of(&instance);
    let site = site_of(&app, source)?;
    let level = app.state::<Arc<Settings>>().release_level().await;
    let mut plan = installer
        .adding()
        .content_plan_newest(&site, &project_id, level)
        .await?;
    plan.look_elsewhere(app.state::<Arc<Modrinth>>().inner().as_ref())
        .await;
    Ok(plan)
}

#[tauri::command]
pub(crate) async fn content_plan(
    instance: InstanceId,
    source: ProjectSource,
    file_id: String,
    sha1: Option<String>,
    app: AppHandle,
) -> Result<ContentPlan, InstallFailure> {
    let instance = app.state::<Instances>().find(&instance).await?;
    let installer = app.state::<Installers>().of(&instance);
    let site = site_of(&app, source)?;
    let mut plan = installer
        .adding()
        .content_plan(&site, &file_id, sha1.as_deref())
        .await?;
    plan.look_elsewhere(app.state::<Arc<Modrinth>>().inner().as_ref())
        .await;
    Ok(plan)
}

#[tauri::command]
pub(crate) async fn content_folder_open(
    instance: InstanceId,
    folder: PackFolder,
    app: AppHandle,
) -> Result<(), OpenFailure> {
    let instance = app.state::<Instances>().find(&instance).await?;
    let installer = app.state::<Installers>().of(&instance);
    let path = installer.manage().content_folder(folder).await?;
    Ok(open::folder(&app, path)?)
}

#[tauri::command]
pub(crate) async fn content_details(
    instance: InstanceId,
    source: ProjectSource,
    project_id: String,
    app: AppHandle,
) -> Result<ProjectDetails, InstallFailure> {
    let instance = app.state::<Instances>().find(&instance).await?;
    let installer = app.state::<Installers>().of(&instance);
    let site = site_of(&app, source)?;
    Ok(installer
        .manage()
        .content_details(&site, &project_id)
        .await?)
}

#[tauri::command]
pub(crate) async fn content_versions(
    instance: InstanceId,
    source: ProjectSource,
    project_id: String,
    page: u32,
    app: AppHandle,
) -> Result<ContentVersions, InstallFailure> {
    let instance = app.state::<Instances>().find(&instance).await?;
    let installer = app.state::<Installers>().of(&instance);
    let site = site_of(&app, source)?;
    let level = app.state::<Arc<Settings>>().release_level().await;
    Ok(installer
        .manage()
        .content_versions(&site, &project_id, page_of(page), level)
        .await?)
}

#[tauri::command]
pub(crate) async fn content_changelog(
    source: ProjectSource,
    project_id: String,
    file_id: String,
    app: AppHandle,
    changelogs: State<'_, Changelogs>,
) -> Result<Option<String>, InstallFailure> {
    let site = site_of(&app, source)?;
    let changelog = changelogs
        .get(&site, &project_id, &file_id)
        .await
        .map_err(InstallError::from)?;
    Ok(changelog)
}

#[tauri::command]
pub(crate) async fn content_install(
    instance: InstanceId,
    source: ProjectSource,
    file_id: String,
    sha1: Option<String>,
    chosen: Vec<String>,
    app: AppHandle,
) -> Result<ContentInstalled, InstallFailure> {
    let instance = app
        .state::<Game>()
        .instance_if_content_may_change(&instance, &app.state::<Instances>())
        .await?;
    let installer = app.state::<Installers>().of(&instance);
    let site = site_of(&app, source)?;
    Ok(installer
        .adding()
        .content_install(&site, &file_id, sha1.as_deref(), &chosen)
        .await?)
}

#[tauri::command]
pub(crate) async fn content_import_plan(
    instance: InstanceId,
    paths: Vec<String>,
    auth: State<'_, Auth>,
    instances: State<'_, Instances>,
    installers: State<'_, Installers>,
    modrinth: State<'_, Arc<Modrinth>>,
    key: State<'_, Arc<CurseforgeKey>>,
) -> Result<Vec<ImportFile>, InstallFailure> {
    let found = instances.find(&instance).await?;
    let curseforge = Curseforge::with_key(auth.inner(), key.inner().clone());
    Ok(installers
        .of(&found)
        .content_import()
        .plan(&paths, modrinth.inner().as_ref(), &curseforge)
        .await?)
}

#[tauri::command]
pub(crate) async fn content_import(
    instance: InstanceId,
    paths: Vec<String>,
    app: AppHandle,
) -> Result<ContentInstalled, InstallFailure> {
    let found = app
        .state::<Game>()
        .instance_if_content_may_change(&instance, &app.state::<Instances>())
        .await?;
    let curseforge = Curseforge::with_key(
        app.state::<Auth>().inner(),
        app.state::<Arc<CurseforgeKey>>().inner().clone(),
    );
    Ok(app
        .state::<Installers>()
        .of(&found)
        .content_import()
        .add(
            &paths,
            app.state::<Arc<Modrinth>>().inner().as_ref(),
            &curseforge,
        )
        .await?)
}

#[tauri::command]
pub(crate) async fn content_update(
    instance: InstanceId,
    source: ProjectSource,
    file_id: String,
    app: AppHandle,
) -> Result<ContentInstalled, InstallFailure> {
    let instance = app
        .state::<Game>()
        .instance_if_content_may_change(&instance, &app.state::<Instances>())
        .await?;
    let installer = app.state::<Installers>().of(&instance);
    let site = site_of(&app, source)?;
    Ok(installer.adding().content_update(&site, &file_id).await?)
}

#[tauri::command]
pub(crate) async fn content_remove_plan(
    instance: InstanceId,
    path: String,
    instances: State<'_, Instances>,
    installers: State<'_, Installers>,
) -> Result<RemovePlan, InstallFailure> {
    let instance = instances.find(&instance).await?;
    Ok(installers
        .of(&instance)
        .manage()
        .content_remove_plan(&path)
        .await?)
}

#[tauri::command]
pub(crate) async fn content_remove(
    instance: InstanceId,
    paths: Vec<String>,
    app: AppHandle,
    installers: State<'_, Installers>,
) -> Result<(), InstallFailure> {
    let instance = app
        .state::<Game>()
        .instance_if_content_may_change(&instance, &app.state::<Instances>())
        .await?;
    Ok(installers
        .of(&instance)
        .manage()
        .content_remove(&paths)
        .await?)
}
