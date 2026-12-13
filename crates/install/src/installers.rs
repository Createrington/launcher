use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{atomic::AtomicUsize, Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use launcher_content::{CurseforgeKey, Modrinth, PackFit};
use launcher_core::{causes::with_causes, files::blocking_or_none};
use tokio::sync::Notify;

use crate::{
    cache::ProjectCache,
    catalog::{pack_fit_of, PackCatalog},
    download::{AppHost, Downloader, ParallelDownloads},
    error::{blocking, InstallError},
    history::DownloadHistory,
    installer::{InstallStatus, Installer, RunningDownload},
    instance::{Instance, InstanceId, Instances},
    java::{self, JavaRuntime},
    latest::Latest,
    layout::Layout,
    loader::{LoaderKind, LoaderSources, LoaderVersion},
    lock::SharedLock,
    mojang::{Mojang, Releases},
    runtime::Held,
    sqlite::DbError,
    storage::{self, StorageUsage},
    tidy::{self, Tidied},
    upkeep::{self, CacheUsage},
};

const RELEASES_FRESH_FOR: Duration = Duration::from_secs(60 * 60);
/// How long the app's word on the newest release of a pack serves again before the app is asked anew. The app keeps its own answer for a minute, so asking sooner would not see a newer release either.
pub(crate) const LATEST_FRESH_FOR: Duration = Duration::from_secs(60);

/// The sites the installers ask about the modpacks that are not the app's: Modrinth for a byte-identical copy of a file CurseForge blocks, and the player's CurseForge key when one is set.
#[derive(Clone)]
pub struct PackSites {
    pub modrinth: Arc<Modrinth>,
    pub curseforge_key: Option<Arc<CurseforgeKey>>,
}

/// Why the installers could not be set up.
#[derive(Debug, thiserror::Error)]
pub enum SetupError {
    #[error("the HTTP client could not be made")]
    Client(#[from] reqwest::Error),
    #[error(transparent)]
    Store(#[from] DbError),
}

/// What the installers of every instance share: the launcher's folders and instances, the sources every install downloads from, the caches, and what the sources last said.
pub(crate) struct Shared {
    pub(crate) layout: Layout,
    pub(crate) instances: Instances,
    pub(crate) downloader: Downloader,
    pub(crate) mojang: Mojang,
    pub(crate) loaders: LoaderSources,
    pub(crate) cache: ProjectCache,
    pub(crate) history: DownloadHistory,
    /// How many installers of this launcher hold the lock on the shared folder: one at most, since the lock is a file lock that a second claim in this process does not get either.
    pub(crate) holding: AtomicUsize,
    pub(crate) latest: Latest,
    pub(crate) sites: PackSites,
    /// Woken when a run of any instance begins or says something new about itself, for `Installers::follow`.
    pub(crate) changes: Notify,
}

impl Shared {
    /// Mojang's releases, read once an hour and shared by the registry and the installers of every instance: a version a pack is checked against was listed within the hour, or longer ago when Mojang cannot be reached, since the last answer of this run serves then.
    pub(crate) async fn releases(&self) -> Result<Releases, InstallError> {
        let kept = self.latest.remembered_releases();
        if let Some((read_at, releases)) = &kept {
            if read_at.elapsed() < RELEASES_FRESH_FOR {
                return Ok(releases.clone());
            }
        }
        match self.mojang.releases(&self.downloader).await {
            Ok(releases) => {
                self.latest.remember_releases(&releases);
                Ok(releases)
            }
            Err(error) => match kept {
                Some((_, releases)) => {
                    log::warn!(
                        "Mojang's list of versions could not be read again, the one from before serves: {}",
                        with_causes(&error)
                    );
                    Ok(releases)
                }
                None => Err(error),
            },
        }
    }

    /// What a modpack has to run on for this launcher to install it: NeoForge, Forge, Fabric or Quilt, on a release among `releases`.
    pub(crate) async fn pack_fit(&self) -> Result<PackFit, InstallError> {
        Ok(pack_fit_of(&self.releases().await?))
    }
}

/// Hands out the installer of each instance. Every instance has one of its own, so an install into one instance runs next to an install into another.
pub struct Installers {
    pub(crate) shared: Arc<Shared>,
    installers: Mutex<HashMap<InstanceId, Arc<Installer>>>,
}

impl Installers {
    /// `root` is the launcher's local data folder and `instances` the instances in it. The project cache and the download history are opened in their folders there; one that cannot be opened lives in memory for this run. `app` is where the files the app serves itself are downloaded from, `sites` what the installs of modpacks that are not the app's ask.
    pub fn new(
        root: impl Into<PathBuf>,
        instances: Instances,
        app: AppHost,
        sites: PackSites,
    ) -> Result<Self, SetupError> {
        let layout = Layout::new(root);
        for folder in [layout.data(), layout.cache()] {
            if let Err(error) = std::fs::create_dir_all(&folder) {
                log::warn!("could not make {}: {error}", folder.display());
            }
        }
        let cache = ProjectCache::open(&layout.projects())?;
        let history = DownloadHistory::open(&layout.downloads())?;
        Ok(Self::with(Shared {
            layout,
            instances,
            downloader: Downloader::new(app)?,
            mojang: Mojang::default(),
            loaders: LoaderSources::default(),
            cache,
            history,
            holding: AtomicUsize::new(0),
            latest: Latest::new(LATEST_FRESH_FOR),
            sites,
            changes: Notify::new(),
        }))
    }

    pub(crate) fn with(shared: Shared) -> Self {
        shared.instances.remove_unfinished_adds();
        Self {
            shared: Arc::new(shared),
            installers: Mutex::default(),
        }
    }

    /// The versions of Minecraft an instance can be made for, the newest first: Mojang's full releases from 1.19 on.
    pub async fn minecraft_versions(&self) -> Result<Vec<String>, InstallError> {
        Ok(self.shared.releases().await?.offered().to_vec())
    }

    /// The versions of a loader an instance for Minecraft `minecraft_version` can be made with, the stable ones first and each group the newest first: NeoForge and Forge as their Mavens publish them for that Minecraft version, Fabric and Quilt as their meta servers list them (a version of those runs on every Minecraft version the server has mappings for). None for a Minecraft version the loader has nothing for; a Minecraft version that does not exist, or is too old for the launcher, fails as that.
    pub async fn loader_versions(
        &self,
        kind: LoaderKind,
        minecraft_version: &str,
    ) -> Result<Vec<LoaderVersion>, InstallError> {
        let shared = &self.shared;
        let versions = kind
            .family()
            .versions(
                &shared.downloader,
                shared.loaders.url(kind),
                minecraft_version,
            )
            .await?;
        if versions.is_empty() {
            // Without Mojang's list nobody can tell a mistyped version from one without a loader: then it stays none.
            if let Ok(releases) = shared.releases().await {
                releases.check(minecraft_version)?;
            }
        }
        Ok(versions)
    }

    /// What a modpack has to run on for this launcher to install it: NeoForge, Forge, Fabric or Quilt, on a version among `minecraft_versions`.
    pub(crate) async fn pack_fit(&self) -> Result<PackFit, InstallError> {
        self.shared.pack_fit().await
    }

    /// The modpacks of the sites: searched, listed, and made into instances.
    pub fn catalog(&self) -> PackCatalog<'_> {
        PackCatalog::new(self)
    }

    /// A new instance without a pack, as `Instances::create_custom` makes it, for a version among `minecraft_versions`: an older release is refused as too old, a version Mojang does not list as not existing.
    pub async fn create_custom(
        &self,
        name: &str,
        minecraft_version: &str,
        loader: Option<&str>,
    ) -> Result<Instance, InstallError> {
        self.shared.releases().await?.check(minecraft_version)?;
        self.shared
            .instances
            .create_custom(name, minecraft_version, loader)
            .await
    }

    /// Whether a repair of any instance is on. It rewrites what the game runs on, so no game starts meanwhile.
    pub(crate) fn is_repairing(&self) -> bool {
        let installers: Vec<Arc<Installer>> = self.installers().values().cloned().collect();
        installers.iter().any(|installer| installer.is_repairing())
    }

    /// Whether the game of `instance` may start now. Refused with `InstallError::Repairing` while a repair of any instance rewrites what the game runs on, and with `InstallError::InProgress` while any run of this instance (an install, a content change, a removal) rewrites or deletes its folder. Ask it after the game counts as running, as `Game::play_when` does: a repair counts in `repairing` before it asks about the game, so of a repair and a game that start in the same moment one always loses. The other runs ask about the game before they claim the installer, so such a run and a game that start in the same moment can both get through.
    pub fn game_allowed(&self, instance: &Instance) -> Result<(), InstallError> {
        if self.is_repairing() {
            return Err(InstallError::Repairing);
        }
        let running = self
            .known(&instance.id)
            .is_some_and(|installer| installer.running.is_claimed());
        match running {
            true => Err(InstallError::InProgress),
            false => Ok(()),
        }
    }

    /// What the installers of every instance downloaded, and how it ended.
    pub fn history(&self) -> &DownloadHistory {
        &self.shared.history
    }

    /// The runs of every instance that are on and said what they download, in the order of their instances.
    pub fn running(&self) -> Vec<RunningDownload> {
        let installers: Vec<Arc<Installer>> = self.installers().values().cloned().collect();
        let mut running: Vec<RunningDownload> = installers
            .iter()
            .filter_map(|installer| installer.download())
            .collect();
        running.sort_by_cached_key(|download| download.instance.to_string());
        running
    }

    /// Whether a run of any instance is on that ending the launcher would cut off: an install, an update, a repair, a removal, a download of content, a copy. A quick change that only claims its instance is none, so what a list does as it is read never counts.
    pub fn is_any_run_on(&self) -> bool {
        let installers: Vec<Arc<Installer>> = self.installers().values().cloned().collect();
        installers.iter().any(|installer| installer.is_in_a_run())
    }

    /// The installer of this instance: the same one for as long as the instance stays in its folder, so what it is doing can be asked and stopped at any time. An instance whose folder was renamed gets a new one, for where it is now.
    pub fn of(&self, instance: &Instance) -> Arc<Installer> {
        let mut installers = self.installers();
        let known = installers
            .get(&instance.id)
            .filter(|known| known.instance.folder() == instance.folder());
        if let Some(known) = known {
            return Arc::clone(known);
        }
        let installer = Arc::new(self.new_for(instance));
        installers.insert(instance.id.clone(), Arc::clone(&installer));
        installer
    }

    /// What the installer of the instance with this ID is doing. Nothing, when the instance was never installed into or is gone.
    pub fn status(&self, id: &InstanceId) -> InstallStatus {
        self.known(id)
            .map_or_else(InstallStatus::idle, |installer| installer.status())
    }

    /// Stops the run of the instance with this ID, as `Installer::cancel` does.
    pub fn cancel(&self, id: &InstanceId) -> bool {
        self.known(id).is_some_and(|installer| installer.cancel())
    }

    /// Deletes the instance, as `Modpack::remove` does. An instance that is gone no longer has an installer.
    pub async fn remove(&self, instance: &Instance) -> Result<(), InstallError> {
        let installer = self.of(instance);
        installer.modpack().remove().await?;
        let mut installers = self.installers();
        let still_this_one = installers
            .get(&instance.id)
            .is_some_and(|kept| Arc::ptr_eq(kept, &installer));
        if still_this_one {
            installers.remove(&instance.id);
        }
        Ok(())
    }

    /// Removes from the shared folder what no instance runs on anymore, as after an install, an update or a removal. Not while another install holds the shared folder, a run of any instance is on, or `game_running` says a game is: then `None`. An install that starts meanwhile waits for it as for another modpack's. A failure is in the log too.
    pub async fn tidy_shared(
        &self,
        game_running: impl FnOnce() -> bool,
    ) -> Result<Option<Tidied>, InstallError> {
        self.tidy_shared_now(game_running)
            .await
            .inspect_err(|error| {
                log::warn!(
                    "the shared folder could not be tidied: {}",
                    with_causes(error)
                )
            })
    }

    async fn tidy_shared_now(
        &self,
        game_running: impl FnOnce() -> bool,
    ) -> Result<Option<Tidied>, InstallError> {
        let Some(_held) = self.claim_shared().await? else {
            return Ok(None);
        };
        if self.is_any_running() || game_running() {
            return Ok(None);
        }
        tidy::tidy(&self.shared).await.map(Some)
    }

    /// What the cache holds.
    pub async fn cache_usage(&self) -> CacheUsage {
        upkeep::usage(&self.shared.layout).await
    }

    /// What the data folder holds, with what a tidy of the shared folder would free.
    pub async fn storage_usage(&self) -> Result<StorageUsage, InstallError> {
        storage::usage(&self.shared).await
    }

    /// Removes from the shared folder what no instance runs on anymore, at the player's request. Refused as `clear_cache` is.
    pub async fn free_unused(
        &self,
        game_running: impl FnOnce() -> bool,
    ) -> Result<Tidied, InstallError> {
        let _held = self.claim_if_idle(game_running).await?;
        tidy::tidy(&self.shared).await
    }

    /// Empties the cache: what the sites said about projects, the leftovers of interrupted downloads, the thumbnails and what else the launcher made of the player's files, and the web cache of the window, which goes when the launcher starts next. Refused with `InProgress` while an install holds the shared folder or a run of any instance is on, and with `GameRunning` while `game_running` says a game is.
    pub async fn clear_cache(
        &self,
        game_running: impl FnOnce() -> bool,
    ) -> Result<(), InstallError> {
        let _held = self.claim_if_idle(game_running).await?;
        upkeep::clear(&self.shared).await
    }

    /// Removes every Java runtime from the shared folder, so the next install or game start downloads it anew. Refused as `clear_cache` is.
    pub async fn remove_java(
        &self,
        game_running: impl FnOnce() -> bool,
    ) -> Result<(), InstallError> {
        let _held = self.claim_if_idle(game_running).await?;
        upkeep::remove_java(&self.shared).await
    }

    /// The Java runtimes the launcher installed for itself, by component.
    pub async fn java_runtimes(&self) -> Result<Vec<JavaRuntime>, InstallError> {
        java::runtimes(&self.shared.layout.shared()).await
    }

    /// The free space of the drive that holds the launcher's data, in bytes. `None` when the system does not answer.
    pub async fn free_space(&self) -> Option<u64> {
        let root = self.shared.layout.root().to_path_buf();
        blocking_or_none("the question for the free disk space", move || {
            crate::disk::free_space(&root).ok()
        })
        .await
        .flatten()
    }

    async fn claim_if_idle(
        &self,
        game_running: impl FnOnce() -> bool,
    ) -> Result<Held<'_>, InstallError> {
        let Some(held) = self.claim_shared().await? else {
            return Err(InstallError::InProgress);
        };
        if self.is_any_running() {
            return Err(InstallError::InProgress);
        }
        if game_running() {
            return Err(InstallError::GameRunning);
        }
        Ok(held)
    }

    async fn claim_shared(&self) -> Result<Option<Held<'_>>, InstallError> {
        let folder = self.shared.layout.shared();
        let claimed =
            blocking(move || SharedLock::try_claim(&folder).map_err(InstallError::Disk)).await?;
        Ok(claimed.map(|lock| Held::new(lock, &self.shared.holding)))
    }

    fn is_any_running(&self) -> bool {
        self.installers()
            .values()
            .any(|installer| installer.running.is_claimed())
    }

    /// Chooses how many files every installer downloads at once, from its next batch on.
    pub fn set_parallel_downloads(&self, count: ParallelDownloads) {
        self.shared.downloader.set_parallel(count);
    }

    pub(crate) fn new_for(&self, instance: &Instance) -> Installer {
        Installer::new(Arc::clone(&self.shared), instance)
    }

    fn known(&self, id: &InstanceId) -> Option<Arc<Installer>> {
        self.installers().get(id).cloned()
    }

    pub(crate) fn installers(&self) -> MutexGuard<'_, HashMap<InstanceId, Arc<Installer>>> {
        self.installers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}
