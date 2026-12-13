use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::Path,
    time::Duration,
};

use launcher_api::{
    ContentFile, ContentPage, ContentTarget, PackFolder, Project, ProjectSource, ReleaseLevel,
};
use launcher_content::{latest_fitting, ContentSource, HashedFile};
use launcher_core::causes::with_causes;
use serde::Serialize;
use tokio::fs;

use crate::{
    content::{
        self, Added, AddedFile, AddedSource, ContentEntry, ContentOrigin, Replacement,
        CONTENT_STAGING_DIR,
    },
    download::Download,
    error::InstallError,
    hash::Sha1,
    history::{DownloadAction, DownloadItem},
    installer::{seconds_now, Installer, Settled, Step},
    manage::{entry_at, fits, newest_file, target_for, target_of, Present},
    marker::InstalledFile,
    pack::{self, key},
    placing::{clear_content_staging, free_path, swap_in},
    progress::Progress,
    project_key::ProjectKey,
};

const DEPENDENCY_LIMIT: usize = 64;

const ELSEWHERE_TIMEOUT: Duration = Duration::from_secs(5);

/// What installing one file brings along: the file, and every dependency its site names, down the required ones. For the player to confirm; `content_install` plans again from the IDs and the SHA-1 of `file`, so nothing else of this comes back from the window.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct ContentPlan {
    pub file: ContentFile,
    pub project: Project,
    pub folder: PackFolder,
    /// The entry of the instance the file takes the place of: the installed file of the same project, as its path.
    pub replaces: Option<String>,
    pub dependencies: Vec<PlannedDependency>,
    /// The same file, byte for byte, on another site that serves it, when no source serves `file`. Filled by `look_elsewhere`; installing it is a plan of its own.
    pub elsewhere: Option<ContentFile>,
}

impl ContentPlan {
    /// The files installing this plan fetches: its own, and the one of every dependency among `chosen` (by project ID) that needs installing.
    pub fn files_with(&self, chosen: &[String]) -> Vec<&ContentFile> {
        let dependencies = self.dependencies.iter();
        let chosen = dependencies.filter_map(|dependency| match &dependency.state {
            DependencyState::Install { file } if chosen.contains(&dependency.project_id) => {
                Some(file.as_ref())
            }
            _ => None,
        });
        std::iter::once(&self.file).chain(chosen).collect()
    }

    /// Looks on `other` for the planned file when no source serves it, by its SHA-1 alone, and names the find in `elsewhere`. Nothing is asked when the file can be downloaded, when it is `other`'s own, or when it takes the place of an installed file, whose record belongs to its own site. A site that fails or takes longer than a few seconds leaves the plan as it is, which is logged.
    pub async fn look_elsewhere(&mut self, other: &impl ContentSource) {
        let site = other.site();
        if self.file.download.url.is_some() || self.file.source == site || self.replaces.is_some() {
            return;
        }
        let asked = [HashedFile {
            sha1: self.file.sha1.clone(),
            fingerprint: 0,
        }];
        let found = match tokio::time::timeout(ELSEWHERE_TIMEOUT, other.identify(&asked)).await {
            Ok(Ok(found)) => found,
            Ok(Err(error)) => {
                log::warn!(
                    "{} did not say whether it holds {}: {}",
                    site.name(),
                    self.file.file_name,
                    with_causes(&error)
                );
                return;
            }
            Err(_) => {
                log::warn!(
                    "{} took too long to say whether it holds {}",
                    site.name(),
                    self.file.file_name
                );
                return;
            }
        };
        self.elsewhere = found
            .into_iter()
            .map(|identified| identified.file)
            .find(|file| {
                file.source == site
                    && file.download.url.is_some()
                    && file.sha1.eq_ignore_ascii_case(&self.file.sha1)
            });
    }
}

/// One project a planned file needs or works with, and what the plan does about it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct PlannedDependency {
    pub project_id: String,
    /// `None` when the site does not know the project.
    pub project: Option<Project>,
    /// Named as needed by the file or by another required dependency, not only as useful.
    pub required: bool,
    #[serde(flatten)]
    pub state: DependencyState,
}

/// What a plan does about one dependency.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
#[serde(
    tag = "state",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum DependencyState {
    /// Installed with the file when the player keeps it ticked.
    Install { file: Box<ContentFile> },
    /// Already in the instance, as the pack's file or the player's.
    Present { path: String },
    /// No source serves it: the player downloads it from its page.
    Manual { file_name: String, page_url: String },
    /// The site knows no file of it for this modpack's Minecraft version and loader.
    Unfit,
}

/// What `content_install` did.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct ContentInstalled {
    /// The paths of the files now in place, relative to the instance.
    pub installed: Vec<String>,
    /// Files left out after the download because a jar in the instance already carries their mod.
    pub skipped: Vec<String>,
}

struct Incoming {
    file: ContentFile,
    folder: PackFolder,
    replaces: Option<String>,
    source: AddedSource,
}

impl Incoming {
    fn of(
        file: ContentFile,
        folder: PackFolder,
        replaces: Option<String>,
    ) -> Result<Self, InstallError> {
        let source = AddedSource::of(&file.source, &file.project_id, &file.id)
            .ok_or_else(|| InstallError::ContentNotFound(file.source.clone()))?;
        Ok(Self {
            file,
            folder,
            replaces,
            source,
        })
    }
}

/// One file of an install, with everything decided before the first file moves.
pub(crate) struct Placement {
    pub(crate) file: ContentFile,
    pub(crate) folder: PackFolder,
    /// The entry the file takes the place of.
    pub(crate) replaced: Option<ContentEntry>,
    pub(crate) path: String,
    pub(crate) sha1: Sha1,
    /// What the record names the file by when it is the player's own.
    pub(crate) source: AddedSource,
}

/// Content the player brings into one instance from a site: planned with what it needs, then downloaded, verified and put into place as a run of the instance.
#[derive(Clone, Copy)]
pub struct ContentAdding<'a> {
    installer: &'a Installer,
}

impl<'a> ContentAdding<'a> {
    pub(crate) fn new(installer: &'a Installer) -> Self {
        Self { installer }
    }

    /// The plan for the file Install means for the project with this ID, as `newest_file` picks it for a project the instance does not hold, made as `content_plan` makes it. `ContentUnfit` when the site lists nothing fitting.
    pub async fn content_plan_newest(
        self,
        source: &impl ContentSource,
        project_id: &str,
        level: ReleaseLevel,
    ) -> Result<ContentPlan, InstallError> {
        let project = source
            .projects(&[project_id])
            .await?
            .into_iter()
            .next()
            .ok_or_else(|| InstallError::ContentNotFound(source.site()))?;
        let game = self
            .installer
            .game()
            .await?
            .ok_or(InstallError::NotInstalled)?;
        let target = target_for(&game, &project.kind)?;
        let file = newest_file(source, project_id, &target, None, level)
            .await?
            .ok_or_else(|| InstallError::ContentUnfit(project.name.clone()))?;
        self.plan_of(source, file, project).await
    }

    /// What installing the file with this ID from `source` brings along, for the player to confirm. A file of a project the pack ships, or the player added, from the other site is refused; the same project on the same site is replaced instead and named in `replaces`. With `sha1`, for a file that was offered or planned by its hash, the file is the one of that ID that carries it: `ContentNotAsOffered` when the site has none.
    pub async fn content_plan(
        self,
        source: &impl ContentSource,
        file_id: &str,
        sha1: Option<&str>,
    ) -> Result<ContentPlan, InstallError> {
        let file = match sha1 {
            None => source.file(file_id).await?,
            Some(sha1) => source
                .file_carrying(file_id, sha1)
                .await?
                .ok_or_else(|| InstallError::ContentNotAsOffered(source.site()))?,
        };
        let project = source
            .projects(&[&file.project_id])
            .await?
            .into_iter()
            .next()
            .ok_or_else(|| InstallError::ContentNotFound(source.site()))?;
        self.plan_of(source, file, project).await
    }

    async fn plan_of(
        self,
        source: &impl ContentSource,
        file: ContentFile,
        project: Project,
    ) -> Result<ContentPlan, InstallError> {
        let manager = self.installer.manage();
        let (record, added) = manager.record_and_added().await?;
        let game = self
            .installer
            .game_of(record.as_ref())?
            .ok_or(InstallError::NotInstalled)?;
        fits(&game, &project.kind)?;
        let target = target_of(&game);
        let folder = project
            .kind
            .folder()
            .ok_or_else(|| InstallError::ContentUnfit(project.name.clone()))?;
        let entries = manager.entries(record.as_ref(), &added).await?;
        let present = manager.present(&entries).await;
        let replaces = replaced_path(&project, &entries, &present)?;
        let dependencies = planned_dependencies(source, &file, &present, &target).await?;
        Ok(ContentPlan {
            file,
            project,
            folder,
            replaces,
            dependencies,
            elsewhere: None,
        })
    }

    /// Installs the file with this ID from `source` and the dependencies among `chosen` (by project ID), planning again from the IDs, and from `sha1` as `content_plan` does, so the file is the one the player was shown: downloads them into a folder of their own, verifies them, and moves them into place once every target is checked. A jar whose mod an installed jar already carries is left out. The record is written after the files, also when a later file fails. Progress shows as a run of this instance, and it can be cancelled until the files move.
    pub async fn content_install(
        self,
        source: &impl ContentSource,
        file_id: &str,
        sha1: Option<&str>,
        chosen: &[String],
    ) -> Result<ContentInstalled, InstallError> {
        let run = |progress| async move {
            let plan = self.content_plan(source, file_id, sha1).await?;
            self.install_planned(source, plan, chosen, &progress).await
        };
        self.installer.run(run).await
    }

    /// Whether the file a plan installs is the one it would take the place of: the installed file of the project has the same bytes, by SHA-1, switched on or off. Installing such a plan changes nothing.
    pub async fn is_in_place(self, plan: &ContentPlan) -> bool {
        let Some(path) = &plan.replaces else {
            return false;
        };
        let installed = self.installer.instance.folder().join(path);
        let held = Sha1::of_file(&installed).await;
        held.is_ok_and(|held| held.to_string() == plan.file.sha1)
    }

    /// Installs what a plan the player was shown and allowed names, and nothing else. It plans again as `content_install` does and refuses with `ContentPlanChanged`, before anything is fetched, when a file it would now install was not among the ones of `shown` with `chosen`, by ID and SHA-1, or when it would take the place of another file. A dependency that got into the instance since is no change: less is installed than was shown, never more.
    pub async fn content_install_as_shown(
        self,
        source: &impl ContentSource,
        shown: &ContentPlan,
        chosen: &[String],
    ) -> Result<ContentInstalled, InstallError> {
        let run = |progress| async move {
            let file = &shown.file;
            let plan = self
                .content_plan(source, &file.id, Some(&file.sha1))
                .await?;
            let allowed = shown.files_with(chosen);
            let is_as_shown = plan.replaces == shown.replaces
                && plan.files_with(chosen).iter().all(|now| {
                    let same = |then: &&ContentFile| then.id == now.id && then.sha1 == now.sha1;
                    allowed.iter().any(same)
                });
            if !is_as_shown {
                return Err(InstallError::ContentPlanChanged);
            }
            self.install_planned(source, plan, chosen, &progress).await
        };
        self.installer.run(run).await
    }

    /// Updates an installed file to the one with this ID from `source`: plans it and installs it with the required dependencies that need installing, as one run of this instance from the first request on.
    pub async fn content_update(
        self,
        source: &impl ContentSource,
        file_id: &str,
    ) -> Result<ContentInstalled, InstallError> {
        let run = |progress| async move {
            let plan = self.content_plan(source, file_id, None).await?;
            let required: Vec<String> = plan
                .dependencies
                .iter()
                .filter(|dependency| {
                    dependency.required
                        && matches!(dependency.state, DependencyState::Install { .. })
                })
                .map(|dependency| dependency.project_id.clone())
                .collect();
            self.install_planned(source, plan, &required, &progress)
                .await
        };
        self.installer.run(run).await
    }

    async fn install_planned(
        self,
        source: &impl ContentSource,
        plan: ContentPlan,
        chosen: &[String],
        progress: &Progress,
    ) -> Result<ContentInstalled, InstallError> {
        let installer = self.installer;
        let manager = installer.manage();
        installer.update_step(Some(Step::Content));
        let (record, mut added) = manager.record_and_added().await?;
        installer
            .game_of(record.as_ref())?
            .ok_or(InstallError::NotInstalled)?;
        let entries = manager.entries(record.as_ref(), &added).await?;
        let instance = installer.instance.folder();
        let replaced = plan
            .replaces
            .as_deref()
            .and_then(|path| entry_at(&entries, path));
        if let Some(ContentOrigin::Pack { file_id: None, .. }) = replaced.map(|entry| &entry.origin)
        {
            return Err(InstallError::PackFile(plan.file.file_name.clone()));
        }

        let (files, items) = incoming_of(&plan, chosen)?;
        let staging = instance.join(CONTENT_STAGING_DIR);
        self.fetch_staged(&staging, &files, items, progress).await?;
        installer.pass_the_last_stop()?;

        let (placements, skipped) = self.plan_placements(&staging, files, &entries).await?;
        let site = source.site();
        let (installed, mut fetched) = self
            .place_all(&staging, placements, &mut added, &site)
            .await?;

        let mut projects = vec![plan.project.clone()];
        projects.extend(
            plan.dependencies
                .iter()
                .filter_map(|dependency| dependency.project.clone()),
        );
        installer.shared.cache.remember(projects).await;
        fetched.extend(
            plan.dependencies
                .iter()
                .filter_map(|dependency| match &dependency.state {
                    DependencyState::Install { file } => Some(file.as_ref().clone()),
                    _ => None,
                }),
        );
        installer.shared.cache.remember_dependencies(&fetched).await;
        Ok(ContentInstalled { installed, skipped })
    }

    async fn fetch_staged(
        self,
        staging: &Path,
        files: &[Incoming],
        items: Vec<DownloadItem>,
        progress: &Progress,
    ) -> Result<(), InstallError> {
        let installer = self.installer;
        let mut downloads = Vec::new();
        for incoming in files {
            let file = &incoming.file;
            let download = Download::of_content(file, staging)
                .map_err(|error| InstallError::content_download(file, error))?;
            downloads.push(download);
        }
        installer.declare(items).await;
        clear_content_staging(staging).await?;
        let fetched = installer.shared.downloader.fetch(downloads, progress).await;
        if let Err(error) = fetched {
            let _ = fs::remove_dir_all(staging).await;
            return Err(error.into());
        }
        Ok(())
    }

    async fn plan_placements(
        self,
        staging: &Path,
        files: Vec<Incoming>,
        entries: &[ContentEntry],
    ) -> Result<(Vec<Placement>, Vec<String>), InstallError> {
        let installer = self.installer;
        let instance = installer.instance.folder();
        let mod_ids = self.installed_mod_ids(entries, &files).await;
        let mut placements = Vec::new();
        let mut skipped = Vec::new();
        let mut taken: HashSet<String> = HashSet::new();
        for incoming in files {
            let Incoming {
                file,
                folder,
                replaces,
                source,
            } = incoming;
            if folder == PackFolder::Mods && replaces.is_none() {
                let found = pack::mod_id_of(staging.join(&file.file_name)).await;
                if found.is_some_and(|mod_id| mod_ids.contains(&mod_id)) {
                    log::info!(
                        "{} is left out, a jar of the instance already carries its mod",
                        file.file_name
                    );
                    installer.settle(&file.file_name, Settled::LeftOut);
                    skipped.push(file.file_name.clone());
                    continue;
                }
            }
            let replaced = replaces
                .as_deref()
                .and_then(|path| entry_at(entries, path))
                .cloned();
            let free = free_path(instance, folder, &file.file_name, replaced.as_ref())
                .await
                .and_then(|path| match taken.insert(key(&path)) {
                    true => Ok(path),
                    false => Err(InstallError::ContentConflict),
                });
            let path = match free {
                Ok(path) => path,
                Err(error) => {
                    let _ = fs::remove_dir_all(staging).await;
                    return Err(error);
                }
            };
            let sha1 = file.sha1.parse().map_err(|_| InstallError::Mismatch)?;
            placements.push(Placement {
                file,
                folder,
                replaced,
                path,
                sha1,
                source,
            });
        }
        Ok((placements, skipped))
    }

    async fn place_all(
        self,
        staging: &Path,
        placements: Vec<Placement>,
        added: &mut Added,
        site: &ProjectSource,
    ) -> Result<(Vec<String>, Vec<ContentFile>), InstallError> {
        let installer = self.installer;
        let now = seconds_now();
        let mut installed = Vec::new();
        let mut fetched = Vec::new();
        let mut failed = None;
        for placement in placements {
            match self.place(staging, placement, now, added).await {
                Ok((path, file)) => {
                    log::info!("installed {path} from {}", site.name());
                    installer.settle(&file.file_name, Settled::Placed);
                    installed.push(path);
                    fetched.push(file);
                }
                Err(error) => {
                    failed = Some(error);
                    break;
                }
            }
        }
        let written = content::write_added(installer.instance.folder(), added)
            .await
            .map_err(InstallError::Disk);
        let _ = fs::remove_dir_all(staging).await;
        if let Some(error) = failed {
            return Err(error);
        }
        written?;
        Ok((installed, fetched))
    }

    /// Moves one downloaded file into place as `swap_in` does and puts it into the record: as a replacement of the pack's file, or as the player's own. The record is the caller's to write.
    pub(crate) async fn place(
        self,
        staging: &Path,
        placement: Placement,
        now: u64,
        added: &mut Added,
    ) -> Result<(String, ContentFile), InstallError> {
        let Placement {
            file,
            folder,
            replaced,
            path,
            sha1,
            source,
        } = placement;
        if let Some(ContentOrigin::Pack { file_id: None, .. }) =
            replaced.as_ref().map(|entry| &entry.origin)
        {
            return Err(InstallError::PackFile(file.file_name.clone()));
        }
        let instance = self.installer.instance.folder();
        let staged = staging.join(&file.file_name);
        swap_in(instance, &staged, folder, &path, replaced.as_ref()).await?;
        match replaced.as_ref().map(|entry| &entry.origin) {
            Some(ContentOrigin::Pack {
                file_id: Some(file_id),
                project_id,
                ..
            }) => {
                let project = project_id.map(ProjectKey::curseforge);
                let replacement = Replacement {
                    file_id: file.id.clone(),
                    pack_file_id: *file_id,
                    file_name: file.file_name.clone(),
                    size: file.size,
                    sha1,
                    dependencies: file.dependencies.clone(),
                    replaced_at: now,
                };
                added.choose(project, *file_id, |choice| {
                    choice.replaced_by = Some(replacement);
                });
                pack::replace_file(
                    instance,
                    *file_id,
                    InstalledFile {
                        path: path.clone(),
                        size: file.size,
                        sha1,
                    },
                )
                .await?;
            }
            _ => {
                if let Some(entry) = &replaced {
                    added.forget_at(&entry.path);
                }
                added.files.push(AddedFile {
                    source,
                    path: path.clone(),
                    size: file.size,
                    sha1,
                    added_at: now,
                    dependencies: file.dependencies.clone(),
                });
            }
        }
        Ok((path, file))
    }

    async fn installed_mod_ids(
        self,
        entries: &[ContentEntry],
        incoming: &[Incoming],
    ) -> HashSet<String> {
        let new_jar = incoming
            .iter()
            .any(|file| file.folder == PackFolder::Mods && file.replaces.is_none());
        if !new_jar {
            return HashSet::new();
        }
        self.installer
            .manage()
            .enabled_jars_by_mod_id(entries)
            .await
            .into_keys()
            .collect()
    }
}

fn replaced_path(
    project: &Project,
    entries: &[ContentEntry],
    present: &Present,
) -> Result<Option<String>, InstallError> {
    let Some(path) = present.path_of(project) else {
        return Ok(None);
    };
    let entry = entry_at(entries, path).ok_or(InstallError::ContentMissing)?;
    match entry.project_key() {
        Some(key) if key.source == project.source => Ok(Some(path.clone())),
        Some(key) if matches!(entry.origin, ContentOrigin::Added { .. }) => {
            Err(InstallError::ContentAddedFrom {
                name: project.name.clone(),
                site: key.source,
            })
        }
        _ => Err(InstallError::ContentInPack(project.name.clone())),
    }
}

async fn planned_dependencies(
    source: &impl ContentSource,
    file: &ContentFile,
    present: &Present,
    target: &ContentTarget,
) -> Result<Vec<PlannedDependency>, InstallError> {
    let site = source.site();
    let mut dependencies = Vec::new();
    let mut seen: HashSet<String> = HashSet::from([file.project_id.clone()]);
    let mut queue: VecDeque<(String, bool)> = file
        .dependencies
        .iter()
        .filter(|dependency| dependency.source == site)
        .map(|dependency| (dependency.project_id.clone(), dependency.required))
        .collect();
    while !queue.is_empty() && seen.len() <= DEPENDENCY_LIMIT {
        let (mut asked, required_of) = level_of(queue.drain(..));
        asked.retain(|id| !seen.contains(id));
        if asked.is_empty() {
            break;
        }
        let ids: Vec<&str> = asked.iter().map(String::as_str).collect();
        let projects: HashMap<String, Project> = source
            .projects(&ids)
            .await?
            .into_iter()
            .map(|project| (project.id.clone(), project))
            .collect();
        let mut found = latest_fitting_files(source, &asked, &projects, present, target).await?;
        for id in asked {
            seen.insert(id.clone());
            let required = required_of.get(&id).copied().unwrap_or(false);
            let project = projects.get(&id).cloned();
            let state = match project.as_ref().map(|project| present.path_of(project)) {
                None => DependencyState::Unfit,
                Some(Some(path)) => DependencyState::Present { path: path.clone() },
                Some(None) => {
                    let fitting = fitting_file(source, &id, found.remove(&id), target).await?;
                    let state = state_of(fitting);
                    if let (true, DependencyState::Install { file }) = (required, &state) {
                        let needed = file
                            .dependencies
                            .iter()
                            .filter(|dependency| dependency.required && dependency.source == site);
                        queue
                            .extend(needed.map(|dependency| (dependency.project_id.clone(), true)));
                    }
                    state
                }
            };
            dependencies.push(PlannedDependency {
                project_id: id,
                project,
                required,
                state,
            });
        }
    }
    Ok(dependencies)
}

fn level_of(level: impl Iterator<Item = (String, bool)>) -> (Vec<String>, HashMap<String, bool>) {
    let mut asked: Vec<String> = Vec::new();
    let mut required_of: HashMap<String, bool> = HashMap::new();
    for (id, required) in level {
        *required_of.entry(id.clone()).or_insert(false) |= required;
        if !asked.contains(&id) {
            asked.push(id);
        }
    }
    (asked, required_of)
}

async fn fitting_file(
    source: &impl ContentSource,
    project_id: &str,
    listed: Option<ContentFile>,
    target: &ContentTarget,
) -> Result<Option<ContentFile>, InstallError> {
    if listed.is_some() {
        return Ok(listed);
    }
    let page = ContentPage { page: 0, limit: 1 };
    match source.files(project_id, target, page).await {
        Ok(listed) => Ok(listed.files.into_iter().next()),
        Err(launcher_content::ContentError::NotFound { .. }) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn state_of(fitting: Option<ContentFile>) -> DependencyState {
    match fitting {
        None => DependencyState::Unfit,
        Some(found) if found.download.url.is_none() => DependencyState::Manual {
            file_name: found.file_name,
            page_url: found.page_url,
        },
        Some(found) => DependencyState::Install {
            file: Box::new(found),
        },
    }
}

fn incoming_of(
    plan: &ContentPlan,
    chosen: &[String],
) -> Result<(Vec<Incoming>, Vec<DownloadItem>), InstallError> {
    let mut files = vec![Incoming::of(
        plan.file.clone(),
        plan.folder,
        plan.replaces.clone(),
    )?];
    let action = match plan.replaces {
        Some(_) => DownloadAction::Update,
        None => DownloadAction::Install,
    };
    let mut items = vec![DownloadItem::of_content(&plan.project, &plan.file, action)];
    for dependency in &plan.dependencies {
        let DependencyState::Install { file } = &dependency.state else {
            continue;
        };
        if !chosen.contains(&dependency.project_id) {
            continue;
        }
        let Some(project) = dependency.project.as_ref() else {
            continue;
        };
        let Some(folder) = project.kind.folder() else {
            continue;
        };
        files.push(Incoming::of(file.as_ref().clone(), folder, None)?);
        items.push(DownloadItem::of_content(
            project,
            file,
            DownloadAction::Install,
        ));
    }
    Ok((files, items))
}

async fn latest_fitting_files(
    source: &impl ContentSource,
    asked: &[String],
    projects: &HashMap<String, Project>,
    present: &Present,
    target: &ContentTarget,
) -> Result<HashMap<String, ContentFile>, InstallError> {
    let mut listed: Vec<(&String, &str)> = Vec::new();
    for id in asked {
        let Some(project) = projects.get(id) else {
            continue;
        };
        if present.path_of(project).is_some() {
            continue;
        }
        if let Some(latest) = latest_fitting(project, &project.kind, target, ReleaseLevel::Alpha) {
            listed.push((id, latest.file_id.as_str()));
        }
    }
    if listed.is_empty() {
        return Ok(HashMap::new());
    }
    let file_ids: Vec<&str> = listed.iter().map(|(_, file_id)| *file_id).collect();
    let mut files = match source.few_files_by_id(&file_ids).await {
        Ok(files) => files,
        Err(launcher_content::ContentError::NotFound { .. }) => Vec::new(),
        Err(error) => return Err(error.into()),
    };
    let mut found = HashMap::new();
    for (id, file_id) in listed {
        if let Some(index) = files.iter().position(|file| file.id == file_id) {
            found.insert(id.clone(), files.swap_remove(index));
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests;
