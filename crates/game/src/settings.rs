use std::{
    io,
    path::{Path, PathBuf},
};

use launcher_api::ReleaseLevel;
use launcher_core::{causes::with_causes, time::seconds_now};
use launcher_install::{InstallError, Instance, ParallelDownloads};
use serde::Serialize;

use crate::{
    backups::AutoBackups,
    error::SettingsError,
    game_window::DuringGame,
    java::JavaProbe,
    memory::{self, MemorySettings},
    notices::{LauncherUpdates, Notifications},
    preferences::{InterfaceScale, Language, Opening, Permission, Theme},
    stored::{self, InstanceSettings, LastView, LauncherSettings, Stored, Write},
};

const SETTINGS_FILE: &str = "launcher.json";
const NO_SETTINGS: &str = "none saved, every setting is at its default";
const NOT_SETTINGS: &str = "the file is not valid settings";

/// How much an instance has been played.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct Playtime {
    /// When the game was last started, in seconds since 1970. `None` until it has been.
    pub last_played_at: Option<u64>,
    /// How long it has been played in all, in seconds, from the window of each run to its end.
    pub played_seconds: u64,
}

/// What the window needs before it is built: its scale, its colours and whose frame it wears.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowSettings {
    pub interface_scale: InterfaceScale,
    pub theme: Theme,
    pub system_window_frame: bool,
}

/// What the launcher takes from its settings before its window is built, from one read of the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartSettings {
    pub window: WindowSettings,
    /// The language the window's page is told before it runs.
    pub language: Language,
    pub verbose_logging: bool,
    pub parallel_downloads: ParallelDownloads,
    /// Where the settings file was moved because it held no valid settings, so the player can be told once. The defaults apply.
    pub set_aside: Option<PathBuf>,
}

/// What the player lets AI clients do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AiClientRules {
    /// Whether an AI client the player runs may call the launcher's tools. Not until the player turns it on.
    pub served: bool,
    /// What an AI client may do with the diagnostic report and the logs. Nothing until chosen otherwise.
    pub logs: Permission,
    /// What an AI client may do to the instances: add, update and switch their content.
    pub instances: Permission,
}

/// The settings of the launcher and of each instance, as their files hold them: one file for the launcher, one in the folder of every instance that has a setting of its own. Every read and every change of those files goes through here.
pub struct Settings {
    path: PathBuf,
    saving: tokio::sync::Mutex<()>,
    pub(crate) java: JavaProbe,
}

impl Settings {
    /// `path` is the file of the launcher's own settings.
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            saving: tokio::sync::Mutex::new(()),
            java: JavaProbe::default(),
        }
    }

    /// What the window opens on: what it showed when the launcher last closed (the Library until an instance was opened), with the Library in front when the player starts there.
    pub async fn opening(&self) -> Opening {
        let launcher = self.read_launcher().await;
        Opening::of(launcher.last_view, launcher.preferences.start_page)
    }

    /// Stores what the window shows now, for the next start. The window stores this by itself, so settings that hold nothing valid are refused like ones that cannot be read, and stay where they are.
    pub async fn set_last_view(&self, view: LastView) -> Result<(), SettingsError> {
        self.change_launcher(Write::Unasked, |launcher| {
            launcher.last_view = view;
            Ok(())
        })
        .await?;
        Ok(())
    }

    /// The launcher's memory setting and this instance's own, when it has one.
    #[cfg(test)]
    pub(crate) async fn memory(&self, instance: &Instance) -> MemorySettings {
        let (launcher, own) = self.read(instance).await;
        memory::settings(
            launcher.memory_mb,
            own.custom_memory_mb,
            memory::total_memory_mb().await,
        )
    }

    /// Gives this instance a memory setting of its own. `None` takes it away, so the launcher's applies again.
    pub async fn set_custom_memory(
        &self,
        instance: &Instance,
        memory_mb: Option<u64>,
    ) -> Result<MemorySettings, SettingsError> {
        let total_mb = memory::total_memory_mb().await;
        let (launcher, own) = self
            .change_own(instance, |launcher, own| {
                own.custom_memory_mb =
                    memory::settings(launcher.memory_mb, memory_mb, total_mb).custom_mb;
            })
            .await?;
        Ok(memory::settings(
            launcher.memory_mb,
            own.custom_memory_mb,
            total_mb,
        ))
    }

    /// Whether the player may add, update, switch off and delete the content of this instance. Off until it is turned on, by the player or by `manage_content`.
    #[cfg(test)]
    pub(crate) async fn content_management(&self, instance: &Instance) -> bool {
        self.read_own(instance).await.content_management
    }

    /// Refuses with `InstallError::ContentUnmanaged` unless content management is on for this instance: asked before content is added, updated, switched or deleted, so the switch holds whoever asks.
    pub async fn check_content_management(&self, instance: &Instance) -> Result<(), InstallError> {
        match self.read_own(instance).await.content_management {
            true => Ok(()),
            false => Err(InstallError::ContentUnmanaged),
        }
    }

    /// Turns content management on for an instance the player just created without a pack: what it holds is theirs to put in. When it cannot be stored the instance stays usable with it off, and the log says why.
    pub async fn manage_content(&self, instance: &Instance) {
        self.note(instance, "the content management", |own| {
            own.content_management = true;
        })
        .await;
    }

    /// When the game of this instance was last started, in seconds since 1970. `None` until it has been.
    pub async fn last_played(&self, instance: &Instance) -> Option<u64> {
        self.read_own(instance).await.last_played_at
    }

    /// How much this instance has been played: the last start and the time in all.
    pub async fn playtime(&self, instance: &Instance) -> Playtime {
        let own = self.read_own(instance).await;
        Playtime {
            last_played_at: own.last_played_at,
            played_seconds: own.played_seconds,
        }
    }

    pub(crate) async fn note_played(&self, instance: &Instance) {
        self.note(instance, "when it was played", |own| {
            own.last_played_at = Some(seconds_now());
        })
        .await;
    }

    pub(crate) async fn note_time_played(&self, instance: &Instance, seconds: u64) {
        if seconds == 0 {
            return;
        }
        self.note(instance, "the time it was played", |own| {
            own.played_seconds = own.played_seconds.saturating_add(seconds);
        })
        .await;
    }

    async fn note(
        &self,
        instance: &Instance,
        what: &str,
        change: impl FnOnce(&mut InstanceSettings),
    ) {
        let path = settings_of(instance);
        let noted = {
            let _saving = self.saving.lock().await;
            match stored::load_for(Write::Unasked, &path).await {
                Ok(before) => {
                    let noting = changed(&path, before, |own| {
                        change(own);
                        Ok(())
                    });
                    noting.await.map(drop)
                }
                Err(error) => Err(SettingsError::Unreadable(error)),
            }
        };
        if let Err(error) = noted {
            let why = with_causes(&error);
            log::warn!("did not note {what} of {}: {why}", instance.id);
        }
    }

    /// The least finished files that count as updates and as a project's newest. Everything until chosen otherwise.
    pub async fn release_level(&self) -> ReleaseLevel {
        self.read_launcher().await.preferences.update_releases
    }

    /// The size of the window's text and controls, as the window is built. 100 percent until chosen otherwise.
    #[cfg(test)]
    pub(crate) async fn interface_scale(&self) -> InterfaceScale {
        self.read_launcher().await.interface_scale
    }

    /// What the player lets AI clients do, as it stands at one moment: one read of the settings, however many tools are decided by it.
    pub async fn ai_client_rules(&self) -> AiClientRules {
        let preferences = self.read_launcher().await.preferences;
        AiClientRules {
            served: preferences.ai_clients,
            logs: preferences.ai_client_logs,
            instances: preferences.ai_client_instances,
        }
    }

    /// The colours of the window. Dark until chosen otherwise.
    pub async fn theme(&self) -> Theme {
        self.read_launcher().await.preferences.theme
    }

    /// Which notices the player wants and whether they reach the desktop. All on until chosen otherwise.
    pub async fn notifications(&self) -> Notifications {
        self.read_launcher().await.notifications()
    }

    /// Whether a new version of the launcher is offered or installed at start. Offered until chosen otherwise.
    pub async fn launcher_updates(&self) -> LauncherUpdates {
        self.read_launcher().await.preferences.launcher_updates
    }

    /// What the launcher does with its window around a run of the game, as the player set it.
    pub async fn during_game(&self) -> DuringGame {
        DuringGame::of(&self.read_launcher().await)
    }

    /// Whether the worlds played in this instance are backed up once its game has ended, and how many backups of a world stay.
    pub async fn auto_backups(&self, instance: &Instance) -> AutoBackups {
        let (launcher, own) = self.read(instance).await;
        AutoBackups::of(&launcher, &own)
    }

    /// What the launcher needs from its settings at start, in one read. A file that holds no valid settings is set aside first, so the next save does not replace what the player wrote in it.
    pub async fn start_settings(&self) -> StartSettings {
        let _saving = self.saving.lock().await;
        let (launcher, set_aside): (LauncherSettings, _) = stored::load_at_start(&self.path).await;
        StartSettings {
            window: WindowSettings {
                interface_scale: launcher.interface_scale,
                theme: launcher.preferences.theme,
                system_window_frame: launcher.preferences.system_window_frame,
            },
            language: launcher.preferences.language,
            verbose_logging: launcher.preferences.verbose_logging,
            parallel_downloads: launcher.parallel_downloads,
            set_aside,
        }
    }

    /// The launcher's settings as stored, the defaults where the file gives none. Writes nothing.
    pub(crate) async fn read_launcher(&self) -> LauncherSettings {
        let _saving = self.saving.lock().await;
        stored::load(&self.path).await
    }

    /// The settings of this instance as stored, the defaults where its file gives none. Writes nothing.
    pub(crate) async fn read_own(&self, instance: &Instance) -> InstanceSettings {
        let _saving = self.saving.lock().await;
        stored::load(&settings_of(instance)).await
    }

    /// `read_launcher` and `read_own` in one go, so no change lands between the two.
    pub(crate) async fn read(&self, instance: &Instance) -> (LauncherSettings, InstanceSettings) {
        let _saving = self.saving.lock().await;
        let launcher = stored::load(&self.path).await;
        let own = stored::load(&settings_of(instance)).await;
        (launcher, own)
    }

    /// The launcher's settings file as a bug report shows it, with what the player typed in free form left out. Says so when none were saved or the file is not valid settings, and `None` when it cannot be read.
    pub(crate) async fn shown_in_report(&self) -> Option<String> {
        let _saving = self.saving.lock().await;
        match tokio::fs::read_to_string(&self.path).await {
            Ok(text) => Some(stored::redacted(&text).unwrap_or_else(|| NOT_SETTINGS.to_owned())),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Some(NO_SETTINGS.to_owned()),
            Err(_) => None,
        }
    }

    /// Lets `change` at the launcher's settings and stores them when they are no longer what the file holds. Answers with what is stored now. When `change` refuses, nothing is written.
    pub(crate) async fn change_launcher(
        &self,
        write: Write,
        change: impl FnOnce(&mut LauncherSettings) -> Result<(), SettingsError>,
    ) -> Result<LauncherSettings, SettingsError> {
        let _saving = self.saving.lock().await;
        let before = stored::load_for(write, &self.path)
            .await
            .map_err(SettingsError::Unreadable)?;
        changed(&self.path, before, change).await
    }

    /// Lets `change` at the settings of this instance, for a change the player asked for, and stores them when they are no longer what the file holds. `change` sees the launcher's settings and cannot change them. Answers with both as they are stored now.
    pub(crate) async fn change_own(
        &self,
        instance: &Instance,
        change: impl FnOnce(&LauncherSettings, &mut InstanceSettings),
    ) -> Result<(LauncherSettings, InstanceSettings), SettingsError> {
        let path = settings_of(instance);
        let _saving = self.saving.lock().await;
        let before = stored::load_for(Write::Asked, &path)
            .await
            .map_err(SettingsError::Unreadable)?;
        let launcher: LauncherSettings = stored::load_for(Write::Asked, &self.path)
            .await
            .map_err(SettingsError::Unreadable)?;
        let own = changed(&path, before, |own| {
            change(&launcher, own);
            Ok(())
        })
        .await?;
        Ok((launcher, own))
    }

    /// Removes the file of the launcher's settings, so the defaults serve.
    pub(crate) async fn forget_launcher(&self) -> Result<(), SettingsError> {
        let _saving = self.saving.lock().await;
        stored::remove(&self.path)
            .await
            .map_err(SettingsError::Save)
    }
}

async fn changed<S: Stored>(
    path: &Path,
    before: S,
    change: impl FnOnce(&mut S) -> Result<(), SettingsError>,
) -> Result<S, SettingsError> {
    let mut settings = before.clone();
    change(&mut settings)?;
    if settings != before {
        stored::store(path, &settings)
            .await
            .map_err(SettingsError::Save)?;
    }
    Ok(settings)
}

fn settings_of(instance: &Instance) -> PathBuf {
    instance.folder().join(SETTINGS_FILE)
}

#[cfg(test)]
mod tests;
