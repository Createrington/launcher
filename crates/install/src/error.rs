use std::{io, time::Duration};

use serde::{Deserialize, Serialize};

use launcher_api::{ApiError, ContentFile, ErrorCode, PackFolder, ProjectSource};
use launcher_content::ContentError;
use launcher_core::{causes::log_causes, files};

use crate::{
    download::{file_names, ContentDownloadError, DownloadError},
    marker::Newer,
    sqlite::DbError,
};

/// Why an install did not finish. The text is what the player reads.
#[derive(Debug, thiserror::Error)]
pub enum InstallError {
    #[error("An install is already running.")]
    InProgress,
    #[error("The install was canceled.")]
    Cancelled,
    #[error("Could not reach the download servers. Check your connection and try again.")]
    Network(#[source] reqwest::Error),
    #[error(
        "The download servers answered with an unexpected error ({status}). Try again in a moment."
    )]
    Service { status: u16 },
    #[error("A download did not match its published hash. Try again.")]
    Mismatch,
    #[error("Could not download {}. Try again in a moment.", .0.join(", "))]
    Downloads(Vec<String>),
    /// Files offered from an address outside the hosts of their source: asking again cannot help.
    #[error("Could not download {}: this launcher does not download from that address. Check for a launcher update.", .0.join(", "))]
    Refused(Vec<String>),
    #[error("The download servers sent an unknown response. Check for a launcher update.")]
    Response(#[source] serde_json::Error),
    #[error("The download servers sent more data than this launcher accepts. Try again.")]
    Oversized,
    /// A pack whose overrides hold more than `limit` bytes together: `entry` is where they go past it.
    #[error("{pack} is too large for this launcher: {entry} takes its files past {}.", at_most(.limit))]
    OversizedPack {
        pack: String,
        entry: String,
        limit: u64,
    },
    #[error("The download servers listed a file outside the game folder.")]
    UnsafePath,
    /// The release puts a file at this path of the instance, where a folder holds files the release does not remove.
    #[error("The modpack adds a file at {0}, where this instance has a folder with files. Move them out of that folder and install again.")]
    FolderInTheWay(String),
    /// The release puts a folder at this path of the instance, where a file is that the release does not remove.
    #[error("The modpack adds a folder at {0}, where this instance has a file. Move that file away and install again.")]
    FileInTheWay(String),
    #[error("Minecraft {0} does not exist.")]
    UnknownVersion(String),
    #[error("Minecraft {0} is too old for this launcher.")]
    UnsupportedVersion(String),
    #[error("No Java is available for this system.")]
    NoRuntime,
    #[error("This launcher cannot install the mod loader \"{0}\".")]
    UnsupportedLoader(String),
    #[error("{0} does not exist.")]
    UnknownLoader(String),
    #[error("{loader} is not made for Minecraft {minecraft}.")]
    LoaderMismatch { loader: String, minecraft: String },
    /// `loader` is the loader's name without a version: no version of it exists for this Minecraft version.
    #[error("{loader} was never made for Minecraft {minecraft}.")]
    LoaderNeverMade { loader: String, minecraft: String },
    #[error(
        "This launcher does not support the mod loader's installer. Check for a launcher update."
    )]
    Profile,
    #[error("A downloaded file is damaged. Try again.")]
    Archive(#[source] zip::result::ZipError),
    #[error("Could not set up the mod loader. Try again.")]
    Processor(#[source] io::Error),
    #[error("The game is not installed yet.")]
    NotInstalled,
    #[error("Could not write the game files. Check that the disk is not full.")]
    Disk(#[source] io::Error),
    /// The instances folder could not be read, or the first instance not made in it.
    #[error("Could not load the instances. Check that the launcher can open its data folder.")]
    Unlisted(#[source] io::Error),
    /// `needed` is what the install still has to write with its margin, `free` what the drive has left, both in bytes.
    #[error("Not enough disk space: the install needs {} and only {} is free. Free up some space and try again.", at_least(.needed), at_most(.free))]
    DiskFull { needed: u64, free: u64 },
    /// Work off the async runtime never answered: it panicked, or the launcher is closing.
    #[error("The install stopped unexpectedly. Try again.")]
    Stopped(#[source] io::Error),
    #[error("Your sign-in has expired. Sign in again to play.")]
    SignedOut,
    #[error("This Minecraft account is not a Createrington member. Apply on the website to join.")]
    NotAMember,
    #[error("This account is banned from Createrington.")]
    Banned,
    /// Not a member and no key of their own: nothing asks CurseForge for this player.
    #[error("CurseForge needs an API key. Add yours in Settings.")]
    CurseforgeUnavailable,
    #[error("Could not reach Createrington, and the instance is not ready to play yet. Try again in a moment.")]
    AppUnavailable,
    #[error("Createrington answered with an error. Try again in a moment.")]
    App(#[source] ApiError),
    /// The app is getting too many requests. `wait` is how long it asked for before the next one, when it said.
    #[error("{}", rate_limited_text(.wait))]
    RateLimited { wait: Option<Duration> },
    #[error("No modpack release is available yet.")]
    NoPack,
    #[error("Createrington no longer offers this modpack.")]
    PackGone,
    #[error("This launcher does not support this modpack release. Check for a launcher update.")]
    Pack,
    #[error("This file is not a modpack.")]
    NotAPack,
    #[error("The modpack's file is no longer in the game folder. Add the modpack again.")]
    PackFileGone,
    /// A file the pack lists by its path and hash alone has no record for a choice about it yet.
    #[error("{0} belongs to the modpack and cannot be replaced or removed yet.")]
    PackFile(String),
    #[error("Release {0} of the modpack can no longer be downloaded. Install the latest release instead.")]
    ReleaseUnavailable(String),
    #[error("Could not reach Createrington to check the game files. Try again in a moment.")]
    RepairUnavailable,
    #[error("Minecraft is running. Close the game first.")]
    GameRunning,
    /// A world of the instance is being backed up, restored, renamed or deleted, so the instance cannot be read whole.
    #[error("A world of this instance is still being changed. Try again when that is done.")]
    WorldsChanging,
    #[error("A repair is checking the game files. Try again when that is done.")]
    Repairing,
    #[error("Could not remove the instance completely. Close programs that use its game folder and try again.")]
    Remove(#[source] io::Error),
    /// The install stopped before these files, which their authors do not let a launcher download: the player fetches them from their pages into the folders named, and installs again.
    #[error("The modpack needs files that must be downloaded manually: {}.", manual_names(.0))]
    ManualFiles(Vec<ManualFile>),
    /// A pack that is not the app's lists required files its site no longer hands out, or of a kind this launcher places nowhere. Named by their IDs in the manifest: nobody told their names.
    #[error("The modpack lists files that cannot be installed: {}. They may have been removed from CurseForge, or this launcher does not support them.", .0.join(", "))]
    PackFilesUnresolved(Vec<String>),
    #[error(
        "This was installed by a newer version of the launcher. Update the launcher to continue."
    )]
    NewerLauncher,
    #[error("This instance is no longer on this computer.")]
    UnknownInstance,
    #[error(
        "This version of the launcher is no longer supported. Update the launcher to continue."
    )]
    UpdateRequired,
    #[error("This file is not in the instance.")]
    ContentMissing,
    #[error("A file with this name is already in the folder.")]
    ContentConflict,
    /// Content management is off for the instance, so its content stays as it is.
    #[error(
        "Content management is disabled for this instance. Enable it in the instance's options first."
    )]
    ContentUnmanaged,
    /// The switched on jar at `path` carries `mod_id` already.
    #[error("{} already contains this mod ({mod_id}). Disable it first.", file_name(.path))]
    ContentDuplicateMod { mod_id: String, path: String },
    #[error("{0} is already part of the modpack.")]
    ContentInPack(String),
    /// The player added the same project from the other site.
    #[error("{name} is already added from {}.", site_name(.site))]
    ContentAddedFrom { name: String, site: ProjectSource },
    #[error("No version of {0} is compatible with this instance's Minecraft version and loader.")]
    ContentUnfit(String),
    #[error("This instance has no mod loader, so it does not support mods.")]
    NoLoader,
    #[error("This launcher does not support this version of the modpack.")]
    PackUnfit,
    #[error("This version of the modpack is for another Minecraft version or loader.")]
    PackForAnotherGame,
    /// `page_url` is where the player downloads the file by hand.
    #[error(
        "{name} must be downloaded manually. Download it from its page and move it to the folder."
    )]
    ContentManual { name: String, page_url: String },
    #[error("{} has no such project or file.", site_name(.0))]
    ContentNotFound(ProjectSource),
    /// The file was offered by its SHA-1, and the site holds no file with it under the ID it gave.
    #[error("{} no longer has this file as it was offered, so it was not installed.", site_name(.0))]
    ContentNotAsOffered(ProjectSource),
    /// What installing would bring is no longer what the player was shown and allowed.
    #[error("What this would install changed after it was shown, so nothing was installed.")]
    ContentPlanChanged,
    #[error("Could not reach {}. Try again in a moment.", site_name(.0.site()))]
    ContentSite(#[source] ContentError),
    #[error("The download history is unavailable right now.")]
    History(#[source] DbError),
    /// The game of the launcher named, as the player calls it, has a world open that the import brings.
    #[error("The game of the {0} has a world open. Close it, then import again.")]
    WorldOpen(String),
    #[error("The instance to import from is no longer on this computer, so nothing was imported.")]
    ImportSourceGone,
    #[error("An earlier import into this instance is waiting for its install. Install it, then import again.")]
    ImportWaiting,
    /// An import that was to replace an instance is in, and the instance it replaces could not be removed, for the reason it holds.
    #[error("The import is done, but the instance it replaces is still in your library: {0}")]
    ReplacedStays(Box<InstallError>),
}

/// What an `InstallError` is to the window, which branches on it: several errors share a kind when the player acts on them alike. Travels in kebab-case, `InProgress` as `in-progress`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "kebab-case")]
pub enum InstallFailureKind {
    InProgress,
    Cancelled,
    Network,
    Service,
    Mismatch,
    Download,
    Refused,
    Response,
    OversizedPack,
    InTheWay,
    UnknownVersion,
    UnsupportedVersion,
    NoRuntime,
    UnknownLoader,
    LoaderMismatch,
    UnsupportedLoader,
    Processor,
    NotInstalled,
    Disk,
    DiskFull,
    Stopped,
    SignedOut,
    NotAMember,
    Banned,
    CurseforgeUnavailable,
    AppUnavailable,
    App,
    RateLimited,
    NoPack,
    PackGone,
    NotAPack,
    PackFileGone,
    PackFile,
    ReleaseUnavailable,
    GameRunning,
    Repairing,
    Remove,
    ManualFiles,
    PackFilesUnresolved,
    NewerLauncher,
    UnknownInstance,
    UpdateRequired,
    ContentMissing,
    ContentConflict,
    ContentUnmanaged,
    ContentDuplicateMod,
    ContentInPack,
    ContentAddedFrom,
    ContentUnfit,
    NoLoader,
    PackUnfit,
    PackForAnotherGame,
    ContentManual,
    ContentNotFound,
    ContentSite,
    History,
    WorldOpen,
    ImportSourceGone,
    ImportWaiting,
    ReplacedStays,
}

/// A file of a pack that the player downloads by hand: its author does not let a launcher do it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct ManualFile {
    pub name: String,
    /// The file's page on its site, where the player downloads it. `None` when the site did not say.
    pub page_url: Option<String>,
    /// The folder of the game the file goes into.
    pub folder: PackFolder,
}

pub(crate) fn manual_names(files: &[ManualFile]) -> String {
    let names: Vec<&str> = files.iter().map(|file| file.name.as_str()).collect();
    names.join(", ")
}

fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

fn rate_limited_text(wait: &Option<Duration>) -> &'static str {
    match wait {
        Some(_) => "Createrington is getting too many requests right now.",
        None => "Createrington is getting too many requests right now. Try again in a moment.",
    }
}

fn whole_seconds(wait: Duration) -> u64 {
    wait.as_secs() + u64::from(wait.subsec_nanos() > 0)
}

fn site_name(site: &ProjectSource) -> &'static str {
    match site {
        ProjectSource::Curseforge => "CurseForge",
        ProjectSource::Modrinth => "Modrinth",
        ProjectSource::Other(_) => "The content site",
    }
}

const BYTES_PER_MB: u64 = 1_000_000;
const BYTES_PER_GB: u64 = 1_000 * BYTES_PER_MB;

fn at_least(bytes: &u64) -> String {
    size(*bytes, u64::div_ceil)
}

fn at_most(bytes: &u64) -> String {
    size(*bytes, |bytes, unit| bytes / unit)
}

fn size(bytes: u64, rounded: fn(u64, u64) -> u64) -> String {
    if bytes < BYTES_PER_GB {
        return format!("{} MB", rounded(bytes, BYTES_PER_MB));
    }
    let tenths = rounded(bytes, BYTES_PER_GB / 10);
    format!("{}.{} GB", tenths / 10, tenths % 10)
}

impl InstallError {
    pub fn kind(&self) -> InstallFailureKind {
        use InstallFailureKind as Kind;
        match self {
            Self::InProgress | Self::WorldsChanging => Kind::InProgress,
            Self::Cancelled => Kind::Cancelled,
            Self::Network(_) => Kind::Network,
            Self::Service { .. } => Kind::Service,
            Self::Mismatch => Kind::Mismatch,
            Self::Downloads(_) => Kind::Download,
            Self::Refused(_) => Kind::Refused,
            Self::Response(_)
            | Self::Oversized
            | Self::UnsafePath
            | Self::Archive(_)
            | Self::Pack => Kind::Response,
            Self::OversizedPack { .. } => Kind::OversizedPack,
            Self::FolderInTheWay(_) | Self::FileInTheWay(_) => Kind::InTheWay,
            Self::UnknownVersion(_) => Kind::UnknownVersion,
            Self::UnsupportedVersion(_) => Kind::UnsupportedVersion,
            Self::NoRuntime => Kind::NoRuntime,
            Self::UnknownLoader(_) => Kind::UnknownLoader,
            Self::LoaderMismatch { .. } | Self::LoaderNeverMade { .. } => Kind::LoaderMismatch,
            Self::UnsupportedLoader(_) | Self::Profile => Kind::UnsupportedLoader,
            Self::Processor(_) => Kind::Processor,
            Self::NotInstalled => Kind::NotInstalled,
            Self::Disk(_) | Self::Unlisted(_) => Kind::Disk,
            Self::DiskFull { .. } => Kind::DiskFull,
            Self::Stopped(_) => Kind::Stopped,
            Self::SignedOut => Kind::SignedOut,
            Self::NotAMember => Kind::NotAMember,
            Self::Banned => Kind::Banned,
            Self::CurseforgeUnavailable => Kind::CurseforgeUnavailable,
            Self::AppUnavailable | Self::RepairUnavailable => Kind::AppUnavailable,
            Self::App(_) => Kind::App,
            Self::RateLimited { .. } => Kind::RateLimited,
            Self::NoPack => Kind::NoPack,
            Self::PackGone => Kind::PackGone,
            Self::NotAPack => Kind::NotAPack,
            Self::PackFileGone => Kind::PackFileGone,
            Self::PackFile(_) => Kind::PackFile,
            Self::ReleaseUnavailable(_) => Kind::ReleaseUnavailable,
            Self::GameRunning => Kind::GameRunning,
            Self::Repairing => Kind::Repairing,
            Self::Remove(_) => Kind::Remove,
            Self::ManualFiles(_) => Kind::ManualFiles,
            Self::PackFilesUnresolved(_) => Kind::PackFilesUnresolved,
            Self::NewerLauncher => Kind::NewerLauncher,
            Self::UnknownInstance => Kind::UnknownInstance,
            Self::UpdateRequired => Kind::UpdateRequired,
            Self::ContentMissing => Kind::ContentMissing,
            Self::ContentConflict => Kind::ContentConflict,
            Self::ContentUnmanaged => Kind::ContentUnmanaged,
            Self::ContentDuplicateMod { .. } => Kind::ContentDuplicateMod,
            Self::ContentInPack(_) => Kind::ContentInPack,
            Self::ContentAddedFrom { .. } => Kind::ContentAddedFrom,
            Self::ContentUnfit(_) => Kind::ContentUnfit,
            Self::NoLoader => Kind::NoLoader,
            Self::PackUnfit => Kind::PackUnfit,
            Self::PackForAnotherGame => Kind::PackForAnotherGame,
            Self::ContentManual { .. } => Kind::ContentManual,
            Self::ContentNotFound(_) | Self::ContentNotAsOffered(_) | Self::ContentPlanChanged => {
                Kind::ContentNotFound
            }
            Self::ContentSite(_) => Kind::ContentSite,
            Self::History(_) => Kind::History,
            Self::WorldOpen(_) => Kind::WorldOpen,
            Self::ImportSourceGone => Kind::ImportSourceGone,
            Self::ImportWaiting => Kind::ImportWaiting,
            Self::ReplacedStays(_) => Kind::ReplacedStays,
        }
    }
}

impl From<ContentError> for InstallError {
    fn from(error: ContentError) -> Self {
        match error {
            ContentError::NotFound { site } => Self::ContentNotFound(site),
            ContentError::UpdateRequired { .. } => Self::UpdateRequired,
            ContentError::NoAccess { .. } => Self::CurseforgeUnavailable,
            ContentError::Session { source, .. } => Self::from(source),
            other => Self::ContentSite(other),
        }
    }
}

impl InstallError {
    /// Why a content file cannot be brought in, told with the file it is about.
    pub(crate) fn content_download(file: &ContentFile, error: ContentDownloadError) -> Self {
        match error {
            ContentDownloadError::Manual => Self::ContentManual {
                name: file.file_name.clone(),
                page_url: file.page_url.clone(),
            },
            ContentDownloadError::Hash(_) => Self::Mismatch,
            ContentDownloadError::Name => Self::UnsafePath,
        }
    }
}

impl From<ApiError> for InstallError {
    fn from(error: ApiError) -> Self {
        match error.code() {
            Some(ErrorCode::PackUnavailable) => Self::NoPack,
            Some(ErrorCode::PackNotFound) => Self::PackGone,
            Some(ErrorCode::NotAMember) => Self::NotAMember,
            Some(ErrorCode::Banned) => Self::Banned,
            Some(ErrorCode::UpdateRequired) => Self::UpdateRequired,
            Some(
                ErrorCode::AuthRequired
                | ErrorCode::TokenExpired
                | ErrorCode::InvalidToken
                | ErrorCode::InvalidRefreshToken,
            ) => Self::SignedOut,
            _ => match error {
                ApiError::SignedOut { .. } => Self::SignedOut,
                ApiError::Network(_) | ApiError::NoSession => Self::AppUnavailable,
                ApiError::Response(_) => Self::Pack,
                ApiError::Refused {
                    status: 429,
                    retry_after,
                    ..
                } => Self::RateLimited { wait: retry_after },
                refused => Self::App(refused),
            },
        }
    }
}

impl From<Newer> for InstallError {
    fn from(_: Newer) -> Self {
        Self::NewerLauncher
    }
}

impl From<DownloadError> for InstallError {
    fn from(error: DownloadError) -> Self {
        match error {
            DownloadError::Network { source, .. } => Self::Network(source),
            DownloadError::Status { name, .. }
            | DownloadError::Mismatch { name }
            | DownloadError::TooSlow { name } => Self::Downloads(vec![name]),
            DownloadError::Address { name } => Self::Refused(vec![name]),
            DownloadError::Files(failed) => {
                let (refused, failed): (Vec<_>, Vec<_>) = failed
                    .into_iter()
                    .partition(|error| matches!(error, DownloadError::Address { .. }));
                let names = |failed: &[DownloadError]| {
                    file_names(failed).into_iter().map(str::to_owned).collect()
                };
                match refused.is_empty() {
                    true => Self::Downloads(names(&failed)),
                    false => Self::Refused(names(&refused)),
                }
            }
            DownloadError::Io { source, .. } => Self::Disk(source),
            DownloadError::Stopped(lost) => Self::Stopped(io::Error::other(lost)),
            DownloadError::Cancelled => Self::Cancelled,
        }
    }
}

/// What the UI receives when an install fails. Carries no download address and no path of this computer; the pages of files the player fetches by hand go along for a `manual-files` failure, the seconds to wait for a `rate-limited` one.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct InstallFailure {
    pub kind: InstallFailureKind,
    pub message: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub manual: Vec<ManualFile>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "bindings", ts(optional))]
    pub retry_after: Option<u64>,
}

impl From<InstallError> for InstallFailure {
    fn from(error: InstallError) -> Self {
        log_causes(&error);
        let kind = error.kind();
        let message = error.to_string();
        let retry_after = match error {
            InstallError::RateLimited { wait } => wait.map(whole_seconds),
            _ => None,
        };
        let manual = match error {
            InstallError::ManualFiles(files) => files,
            _ => Vec::new(),
        };
        Self {
            kind,
            message,
            manual,
            retry_after,
        }
    }
}

pub(crate) async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, InstallError> + Send + 'static,
) -> Result<T, InstallError> {
    files::blocking(InstallError::Stopped, work).await
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    #[test]
    fn download_failure_becomes_what_the_player_can_act_on() {
        let status = || DownloadError::Status {
            name: "java.exe".into(),
            status: 503,
        };
        let mismatch = || DownloadError::Mismatch {
            name: "create.jar".into(),
        };
        let slow = || DownloadError::TooSlow {
            name: "pack.zip".into(),
        };
        for (failed, names) in [
            (status(), "java.exe"),
            (mismatch(), "create.jar"),
            (slow(), "pack.zip"),
            (
                DownloadError::Files(vec![status(), mismatch(), status()]),
                "create.jar, java.exe",
            ),
            (
                DownloadError::Files(vec![slow(), status()]),
                "java.exe, pack.zip",
            ),
        ] {
            let error = InstallError::from(failed);
            assert_eq!(error.kind(), InstallFailureKind::Download);
            assert_eq!(
                error.to_string(),
                format!("Could not download {names}. Try again in a moment.")
            );
        }

        let address = || DownloadError::Address {
            name: "pack.zip".into(),
        };
        for failed in [
            address(),
            DownloadError::Files(vec![status(), address(), mismatch()]),
        ] {
            let error = InstallError::from(failed);
            assert_eq!(error.kind(), InstallFailureKind::Refused);
            assert_eq!(
                error.to_string(),
                "Could not download pack.zip: this launcher does not download from that address. Check for a launcher update."
            );
        }

        let disk = DownloadError::Io {
            path: PathBuf::from("java.exe"),
            source: io::Error::other("disk full"),
        };
        assert!(matches!(InstallError::from(disk), InstallError::Disk(_)));
    }

    #[test]
    fn failure_serialises_kind_and_message_only() {
        let failure = InstallFailure::from(InstallError::UnknownVersion("1.99".into()));
        let value = serde_json::to_value(failure).unwrap();
        assert_eq!(value["kind"], "unknown-version");
        assert_eq!(value["message"], "Minecraft 1.99 does not exist.");
        assert_eq!(value.as_object().unwrap().len(), 2);
    }

    #[test]
    fn a_world_being_changed_is_waited_for_like_a_run_and_says_what_it_is() {
        let failure = InstallFailure::from(InstallError::WorldsChanging);
        assert_eq!(failure.kind, InstallFailureKind::InProgress);
        assert_eq!(
            failure.message,
            "A world of this instance is still being changed. Try again when that is done."
        );
        let running = InstallFailure::from(InstallError::InProgress);
        assert_eq!(running.kind, InstallFailureKind::InProgress);
        assert_ne!(running.message, failure.message);
    }

    #[test]
    fn answer_of_the_app_becomes_what_the_player_can_act_on() {
        let refused = |status: u16, code: Option<ErrorCode>| ApiError::Refused {
            status,
            code,
            message: String::new(),
            retry_after: None,
        };
        assert!(matches!(
            InstallError::from(refused(404, Some(ErrorCode::PackUnavailable))),
            InstallError::NoPack
        ));
        let gone = InstallError::from(refused(404, Some(ErrorCode::PackNotFound)));
        assert!(matches!(gone, InstallError::PackGone));
        assert_eq!(gone.kind(), InstallFailureKind::PackGone);
        for code in [ErrorCode::AuthRequired, ErrorCode::TokenExpired] {
            assert!(matches!(
                InstallError::from(refused(401, Some(code))),
                InstallError::SignedOut
            ));
        }
        assert!(matches!(
            InstallError::from(ApiError::SignedOut { code: None }),
            InstallError::SignedOut
        ));
        assert!(matches!(
            InstallError::from(refused(403, Some(ErrorCode::NotAMember))),
            InstallError::NotAMember
        ));
        let banned = InstallError::from(ApiError::SignedOut {
            code: Some(ErrorCode::Banned),
        });
        assert!(matches!(banned, InstallError::Banned));
        assert_eq!(banned.kind(), InstallFailureKind::Banned);
        let no_access = InstallError::from(ContentError::NoAccess {
            site: ProjectSource::Curseforge,
        });
        assert!(matches!(no_access, InstallError::CurseforgeUnavailable));
        assert_eq!(no_access.kind(), InstallFailureKind::CurseforgeUnavailable);
        assert!(matches!(
            InstallError::from(refused(503, Some(ErrorCode::FileSourcesUnavailable))),
            InstallError::App(_)
        ));
        let limited = InstallError::from(refused(429, None));
        assert!(matches!(limited, InstallError::RateLimited { wait: None }));
        assert_eq!(limited.kind(), InstallFailureKind::RateLimited);
        assert!(limited.to_string().ends_with("Try again in a moment."));
        let failure = serde_json::to_value(InstallFailure::from(limited)).unwrap();
        assert!(failure.get("retryAfter").is_none(), "no wait travels");
        let limited = InstallError::from(ApiError::Refused {
            status: 429,
            code: None,
            message: String::new(),
            retry_after: Some(Duration::from_millis(6500)),
        });
        assert!(!limited.to_string().contains("Try again"));
        let failure = serde_json::to_value(InstallFailure::from(limited)).unwrap();
        assert_eq!(failure["kind"], "rate-limited");
        assert_eq!(failure["retryAfter"], 7);
        assert!(matches!(
            InstallError::from(ApiError::NoSession),
            InstallError::AppUnavailable
        ));
        let outdated = InstallError::from(ApiError::UpdateRequired);
        assert!(matches!(outdated, InstallError::UpdateRequired));
        assert_eq!(outdated.kind(), InstallFailureKind::UpdateRequired);

        let by_hand = |name: &str| ManualFile {
            name: name.into(),
            page_url: Some(format!("https://www.curseforge.com/files/{name}")),
            folder: PackFolder::Mods,
        };
        let manual = InstallError::ManualFiles(vec![by_hand("a.jar"), by_hand("b.jar")]);
        assert!(manual
            .to_string()
            .ends_with("downloaded manually: a.jar, b.jar."));
        assert_eq!(manual.kind(), InstallFailureKind::ManualFiles);
        let failure = InstallFailure::from(manual);
        assert_eq!(failure.kind, InstallFailureKind::ManualFiles);
        assert_eq!(failure.manual.len(), 2);
        assert_eq!(
            serde_json::to_value(&failure).unwrap()["manual"][1],
            serde_json::json!({
                "name": "b.jar",
                "pageUrl": "https://www.curseforge.com/files/b.jar",
                "folder": "mods",
            })
        );
        let plain = serde_json::to_value(InstallFailure::from(InstallError::NoPack)).unwrap();
        assert!(plain.get("manual").is_none(), "no empty list travels");
    }

    #[test]
    fn answer_of_a_content_site_becomes_what_the_player_can_act_on() {
        let modrinth = ProjectSource::Modrinth;
        let missing = InstallError::from(ContentError::NotFound {
            site: modrinth.clone(),
        });
        assert_eq!(missing.kind(), InstallFailureKind::ContentNotFound);
        assert_eq!(missing.to_string(), "Modrinth has no such project or file.");
        let changed = InstallError::ContentNotAsOffered(modrinth.clone());
        assert_eq!(changed.kind(), InstallFailureKind::ContentNotFound);
        assert_eq!(
            changed.to_string(),
            "Modrinth no longer has this file as it was offered, so it was not installed."
        );
        let down = InstallError::from(ContentError::Unavailable {
            site: ProjectSource::Curseforge,
            status: 503,
        });
        assert_eq!(down.kind(), InstallFailureKind::ContentSite);
        assert!(down.to_string().starts_with("Could not reach CurseForge"));
        assert!(matches!(
            InstallError::from(ContentError::UpdateRequired {
                site: modrinth.clone()
            }),
            InstallError::UpdateRequired
        ));
        let signed_out = InstallError::from(ContentError::Session {
            site: modrinth,
            source: ApiError::NoSession,
        });
        assert!(matches!(signed_out, InstallError::AppUnavailable));
        let manual = InstallError::ContentManual {
            name: "x.jar".into(),
            page_url: "https://example.com/x".into(),
        };
        assert_eq!(manual.kind(), InstallFailureKind::ContentManual);
        assert!(manual
            .to_string()
            .starts_with("x.jar must be downloaded manually"));
        let duplicate = InstallError::ContentDuplicateMod {
            mod_id: "lithium".into(),
            path: "mods/lithium.jar".into(),
        };
        assert_eq!(duplicate.kind(), InstallFailureKind::ContentDuplicateMod);
        assert_eq!(
            duplicate.to_string(),
            "lithium.jar already contains this mod (lithium). Disable it first."
        );
    }

    #[test]
    fn full_drive_is_told_with_the_space_the_install_needs_and_the_space_that_is_free() {
        let full = |needed, free| InstallError::DiskFull { needed, free }.to_string();
        assert_eq!(
            full(1_540_000_001, 912_999_999),
            "Not enough disk space: the install needs 1.6 GB and only 912 MB is free. Free up some space and try again."
        );
        assert!(full(105_000_000, 0).contains("needs 105 MB and only 0 MB is free"));
        assert!(full(2_000_000_000, 1_999_999_999).contains("needs 2.0 GB and only 1.9 GB"));
        assert!(full(999_000_001, 999_000_000).contains("needs 1000 MB and only 999 MB"));
        assert_eq!(
            InstallError::DiskFull { needed: 1, free: 0 }.kind(),
            InstallFailureKind::DiskFull
        );
        assert_eq!(
            serde_json::to_value(InstallFailureKind::DiskFull).unwrap(),
            "disk-full"
        );
    }

    #[tokio::test]
    async fn lost_work_is_a_stopped_install_and_never_a_full_disk() {
        let lost = blocking(|| -> Result<(), InstallError> { panic!("the work fell over") }).await;
        let error = lost.unwrap_err();
        assert_eq!(error.kind(), InstallFailureKind::Stopped);
        assert_eq!(
            error.to_string(),
            "The install stopped unexpectedly. Try again."
        );
        assert!(launcher_core::causes::with_causes(&error).contains("panicked"));
    }
}
