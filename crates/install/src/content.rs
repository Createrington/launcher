use std::{
    collections::HashMap,
    io,
    path::{Path, PathBuf},
};

use launcher_api::{ContentDependency, PackFileSource, PackFolder, ProjectSource};
use launcher_core::files::size_of;
use serde::{Deserialize, Serialize};

use crate::{
    error::InstallError,
    hash::Sha1,
    inspect,
    layout::{safe_relative, single_name},
    manage::is_gone,
    marker::{self, Versioned},
    pack::{key, toggled, PackRecord, DISABLED_SUFFIX},
    project_key::ProjectKey,
};

pub(crate) const ADDED_FILE: &str = "added.json";
/// Where content is downloaded to before it is moved into its folder.
pub(crate) const CONTENT_STAGING_DIR: &str = "content.new";
/// The folders of the instance that hold content.
pub(crate) const FOLDERS: [PackFolder; 3] = [
    PackFolder::Mods,
    PackFolder::Resourcepacks,
    PackFolder::Shaderpacks,
];
const JAR: &str = ".jar";

/// One entry of a content folder as a path of the instance names it: the folder, and one name in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ContentPath<'a> {
    pub folder: PackFolder,
    pub name: &'a str,
}

impl<'a> ContentPath<'a> {
    /// The entry `path` names: a content folder, one forward slash, and a name `named` takes. `None` for any other path, like one that goes deeper.
    pub(crate) fn parse(path: &'a str) -> Option<Self> {
        let (folder, name) = path.split_once('/')?;
        let folder = FOLDERS.into_iter().find(|known| known.name() == folder)?;
        Self::named(folder, name)
    }

    /// The entry called `name` in `folder`, when `name` is one plain name.
    pub(crate) fn named(folder: PackFolder, name: &'a str) -> Option<Self> {
        let name = single_name(name)?;
        Some(Self { folder, name })
    }

    /// Whether the entry is a jar of the mods folder, switched on or off.
    pub(crate) fn is_mod_jar(self) -> bool {
        self.folder == PackFolder::Mods && is_jar_name(self.name)
    }
}

/// Whether a file called `name` is a jar, switched on or off.
pub(crate) fn is_jar_name(name: &str) -> bool {
    let name = name.to_lowercase();
    let name = name.strip_suffix(DISABLED_SUFFIX).unwrap_or(&name);
    name.ends_with(JAR)
}

/// The content folder a path of the instance lies in, however deep.
pub(crate) fn folder_of(path: &str) -> Option<PackFolder> {
    let first = path.split('/').next()?;
    FOLDERS.into_iter().find(|folder| folder.name() == first)
}

/// Where content a player added through the launcher comes from, with the IDs to look it up again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
#[serde(
    tag = "source",
    rename_all = "lowercase",
    rename_all_fields = "camelCase"
)]
pub enum AddedSource {
    Curseforge {
        project_id: u64,
        file_id: u64,
    },
    Modrinth {
        project_id: String,
        version_id: String,
    },
}

impl AddedSource {
    /// The record of the file `site` knows by these IDs. `None` when the record cannot name it: a CurseForge ID that is no number, or a site the record does not know.
    pub(crate) fn of(site: &ProjectSource, project_id: &str, file_id: &str) -> Option<Self> {
        match site {
            ProjectSource::Curseforge => Some(Self::Curseforge {
                project_id: project_id.parse().ok()?,
                file_id: file_id.parse().ok()?,
            }),
            ProjectSource::Modrinth => Some(Self::Modrinth {
                project_id: project_id.to_owned(),
                version_id: file_id.to_owned(),
            }),
            ProjectSource::Other(_) => None,
        }
    }

    pub(crate) fn project_key(&self) -> ProjectKey {
        match self {
            Self::Curseforge { project_id, .. } => ProjectKey::curseforge(*project_id),
            Self::Modrinth { project_id, .. } => ProjectKey {
                source: ProjectSource::Modrinth,
                id: project_id.clone(),
            },
        }
    }
}

/// One mod, resource pack or shader the player added through the launcher, as the instance records it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AddedFile {
    #[serde(flatten)]
    pub source: AddedSource,
    /// Relative to the instance, with forward slashes, as the launcher put the file there.
    pub path: String,
    pub size: u64,
    pub sha1: Sha1,
    /// In seconds since 1970.
    pub added_at: u64,
    /// What the file's site said the file needs or works with, when it was installed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dependencies: Vec<ContentDependency>,
}

impl AddedFile {
    pub(crate) fn project_key(&self) -> ProjectKey {
        self.source.project_key()
    }

    pub(crate) fn file_id(&self) -> String {
        match &self.source {
            AddedSource::Curseforge { file_id, .. } => file_id.to_string(),
            AddedSource::Modrinth { version_id, .. } => version_id.clone(),
        }
    }

    pub(crate) fn is_at(&self, path: &str) -> bool {
        let key_of = key(path);
        key(&self.path) == key_of || key(&toggled(&self.path)) == key_of
    }
}

/// Which of the pack's files a choice is about: its project, so a release that replaces the file keeps the choice, or the file itself when the app knows no project for it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged, rename_all_fields = "camelCase")]
pub enum ChoiceOf {
    Project {
        source: ProjectSource,
        project_id: String,
    },
    File {
        file_id: u64,
    },
}

/// Another file of the same project that the player put in the place of the pack's file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Replacement {
    /// CurseForge's file ID, or Modrinth's version ID.
    pub file_id: String,
    /// The pack's file it took the place of. A release that ships that same file leaves the choice alone, whichever is newer.
    pub pack_file_id: u64,
    pub file_name: String,
    pub size: u64,
    pub sha1: Sha1,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dependencies: Vec<ContentDependency>,
    /// In seconds since 1970.
    pub replaced_at: u64,
}

/// What the player chose for one of the pack's own files. The check before the game keeps to it, a pack update keeps it, Repair forgets it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Choice {
    #[serde(flatten)]
    pub of: ChoiceOf,
    /// Switched on or off, whatever the pack ships.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replaced_by: Option<Replacement>,
    /// The player deleted the file. Kept by project, it covers every file of the project a release ships, so a newer file stays deleted too; a file of a project the pack ships several files of is kept by the file itself, and a newer file of it comes back.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub removed: bool,
}

impl Choice {
    fn is_about(&self, project: Option<&ProjectKey>, file_id: u64) -> bool {
        match &self.of {
            ChoiceOf::Project { source, project_id } => {
                project.is_some_and(|of| of.source == *source && of.id == *project_id)
            }
            ChoiceOf::File { file_id: of } => *of == file_id,
        }
    }

    fn says_nothing(&self) -> bool {
        self.enabled.is_none() && self.replaced_by.is_none() && !self.removed
    }
}

/// The instance's record of what the player did to its content: the files added through the launcher, and the choices about the pack's own files.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Added {
    pub files: Vec<AddedFile>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<Choice>,
}

impl Versioned for Added {
    const FORMAT: u32 = 1;
}

impl Added {
    /// The choice about a pack file: by its project when one is known, else by the file itself.
    pub(crate) fn choice_for(&self, project: Option<&ProjectKey>, file_id: u64) -> Option<&Choice> {
        self.choices
            .iter()
            .find(|choice| choice.is_about(project, file_id))
    }

    /// Whether the player deleted this pack file: its whole project, or the file itself.
    pub(crate) fn has_removed(&self, project: &ProjectKey, file_id: u64) -> bool {
        self.choices
            .iter()
            .any(|choice| choice.removed && choice.is_about(Some(project), file_id))
    }

    /// Changes the choice about a pack file, making it when there is none. A choice that then says nothing is dropped.
    pub(crate) fn choose(
        &mut self,
        project: Option<ProjectKey>,
        file_id: u64,
        change: impl FnOnce(&mut Choice),
    ) {
        let found = self
            .choices
            .iter()
            .position(|choice| choice.is_about(project.as_ref(), file_id));
        let index = match found {
            Some(index) => index,
            None => {
                let of = match project {
                    Some(ProjectKey { source, id }) => ChoiceOf::Project {
                        source,
                        project_id: id,
                    },
                    None => ChoiceOf::File { file_id },
                };
                self.choices.push(Choice {
                    of,
                    enabled: None,
                    replaced_by: None,
                    removed: false,
                });
                self.choices.len() - 1
            }
        };
        change(&mut self.choices[index]);
        if self.choices[index].says_nothing() {
            self.choices.remove(index);
        }
    }

    /// Forgets every added file that is at `path`, switched on or off.
    pub(crate) fn forget_at(&mut self, path: &str) -> bool {
        let before = self.files.len();
        self.files.retain(|file| !file.is_at(path));
        self.files.len() != before
    }
}

/// Where a file of an instance came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS), ts(export))]
#[serde(
    tag = "origin",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum ContentOrigin {
    /// The installed pack release shipped it. For a CurseForge file the project and the source are known once the app has been asked about the file; a file of a pack that lists its files by path and hash alone, like a Modrinth pack, has no ID and no project, and `matched` names the project a site matched its hash to while the contents are listed. `replaced_by` names the file the player put in the pack's place, by its ID on the project's site.
    Pack {
        file_id: Option<u64>,
        project_id: Option<u64>,
        source: Option<PackFileSource>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "bindings", ts(optional))]
        replaced_by: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "bindings", ts(optional))]
        matched: Option<Identified>,
    },
    /// The player added it through the launcher.
    Added {
        #[serde(flatten)]
        source: AddedSource,
        added_at: u64,
    },
    /// The player, or the game, put it into the folder, and no site has matched it to a project yet: once one does, the file is recorded as added.
    ByHand,
}

/// Which project and file a site matched a file to by its hash.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct Identified {
    pub source: ProjectSource,
    pub project_id: String,
    /// CurseForge's file ID, or Modrinth's version ID.
    pub file_id: String,
}

impl Identified {
    pub(crate) fn project_key(&self) -> ProjectKey {
        ProjectKey {
            source: self.source.clone(),
            id: self.project_id.clone(),
        }
    }
}

/// What an entry of a content folder is on disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "lowercase")]
pub enum EntryKind {
    File,
    /// An unpacked resource pack or shader.
    Folder,
}

/// One mod, resource pack or shader an instance holds, as its folder has it right now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ContentEntry {
    pub folder: PackFolder,
    pub kind: EntryKind,
    /// The name in the folder, without the ending that switches a file off.
    pub name: String,
    /// Relative to the instance, with forward slashes.
    pub path: String,
    /// Of the file, or of everything inside for a folder.
    pub size: u64,
    pub enabled: bool,
    pub origin: ContentOrigin,
}

/// One entry of the instance as the window shows it: the entry itself, and what the app, the cache and the file say about it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ContentItem {
    #[serde(flatten)]
    pub entry: ContentEntry,
    /// The project's name, else what the file calls itself, else the file's name without its ending.
    pub title: String,
    pub version: Option<String>,
    pub author: Option<String>,
    pub summary: Option<String>,
    /// The project's picture, as the app gave its address.
    pub icon_url: Option<String>,
    /// The entry inside the file, or the file inside the folder, that holds the file's own logo.
    pub logo: Option<String>,
    pub page_url: Option<String>,
}

impl ContentEntry {
    /// The project the entry belongs to, when a record names one.
    pub fn project_key(&self) -> Option<ProjectKey> {
        match &self.origin {
            ContentOrigin::Pack {
                project_id: Some(id),
                ..
            } => Some(ProjectKey::curseforge(*id)),
            ContentOrigin::Pack {
                matched: Some(found),
                ..
            } => Some(found.project_key()),
            ContentOrigin::Pack { .. } | ContentOrigin::ByHand => None,
            ContentOrigin::Added { source, .. } => Some(source.project_key()),
        }
    }

    /// The CurseForge file ID of a pack file.
    pub(crate) fn pack_file_id(&self) -> Option<u64> {
        match self.origin {
            ContentOrigin::Pack { file_id, .. } => file_id,
            _ => None,
        }
    }
}

/// The logo of the entry at `path` in the instance, for the window. `path` is a content folder and a name, `entry` the logo the file names. Anything else is refused before the disk is touched.
pub async fn logo(
    instance: &Path,
    path: &str,
    entry: &str,
) -> io::Result<Option<(Vec<u8>, &'static str)>> {
    let found = ContentPath::parse(path)
        .filter(|_| safe_relative(entry).is_some())
        .ok_or_else(|| io::Error::other("not a logo of this instance"))?;
    let on_disk = instance.join(found.folder.name()).join(found.name);
    let entry = entry.to_owned();
    tokio::task::spawn_blocking(move || {
        let kind = match std::fs::symlink_metadata(&on_disk) {
            Ok(found) if found.is_dir() => EntryKind::Folder,
            Ok(_) => EntryKind::File,
            Err(error) => return Err(error),
        };
        inspect::logo(&on_disk, kind, &entry)
    })
    .await
    .map_err(io::Error::other)?
}

struct Known {
    origin: ContentOrigin,
    size: u64,
    sha1: Sha1,
}

struct Claim {
    entry: usize,
    on_disk: PathBuf,
    exact: bool,
}

fn is_content(folder: PackFolder, kind: EntryKind, name: &str) -> bool {
    if name.starts_with('.') {
        return false;
    }
    let lower = name.to_lowercase();
    match (folder, kind) {
        (PackFolder::Mods, EntryKind::File) => lower.ends_with(JAR),
        (PackFolder::Mods, EntryKind::Folder) => false,
        (_, EntryKind::File) => lower.ends_with(".zip"),
        (_, EntryKind::Folder) => true,
    }
}

fn recorded_one(claims: &[Claim], known: &Known) -> usize {
    let by_size: Vec<&Claim> = claims
        .iter()
        .filter(|claim| {
            std::fs::metadata(&claim.on_disk).is_ok_and(|found| found.len() == known.size)
        })
        .collect();
    let candidates = match by_size.len() {
        0 => claims.iter().collect(),
        _ => by_size,
    };
    if candidates.len() == 1 {
        return candidates[0].entry;
    }
    let by_hash: Vec<&Claim> = candidates
        .iter()
        .copied()
        .filter(|claim| Sha1::read(&claim.on_disk).is_ok_and(|sha1| sha1 == known.sha1))
        .collect();
    let candidates = match by_hash.len() {
        0 => candidates,
        _ => by_hash,
    };
    candidates
        .iter()
        .copied()
        .find(|claim| claim.exact)
        .unwrap_or(candidates[0])
        .entry
}

/// The player's record of the instance's content: what was added through the launcher and what was chosen about the pack's files. An instance without the record has neither. A record a newer launcher wrote is an error. An added file whose path is not one name in a content folder is left out: the launcher writes no other path there, and the record lies in the game folder, where a pack and the game write, while its paths are removed and moved on the disk.
pub(crate) async fn added(instance: &Path) -> Result<Added, InstallError> {
    let record: Option<Added> = marker::read(&instance.join(ADDED_FILE)).await?;
    let mut added = record.unwrap_or_default();
    added.files.retain(|file| {
        let placed = ContentPath::parse(&file.path).is_some();
        if !placed {
            log::warn!(
                "{} in the record of added content is no file of a content folder, the launcher did not write it: left out",
                file.path
            );
        }
        placed
    });
    Ok(added)
}

/// Writes the record, or removes it when it says nothing.
pub(crate) async fn write_added(instance: &Path, added: &Added) -> io::Result<()> {
    let path = instance.join(ADDED_FILE);
    if added.files.is_empty() && added.choices.is_empty() {
        return marker::remove(&path).await;
    }
    marker::write(&path, added).await
}

/// The content in the mods, resource packs and shaders folders of the instance, told apart by where it came from: a `.jar` in `mods`, a `.zip` or a folder in the other two, each with or without the ending that switches it off, and every file a record names whatever it is called. Hidden entries and what the game keeps next to the content (a loader's working folder, a shader's settings file) are left out. A file of the pack or of the added content is recognised whether the player switched it on or off since; when a file and its switched twin both answer to one recorded path, the one that matches the record by size, then by hash, is the recorded one and the other was put there by hand. An entry that vanishes while the folders are read is left out.
pub(crate) async fn list(
    instance: &Path,
    record: Option<&PackRecord>,
    added: &Added,
) -> io::Result<Vec<ContentEntry>> {
    let known = known_files(record, added);
    let instance = instance.to_owned();
    tokio::task::spawn_blocking(move || scan(&instance, &known))
        .await
        .map_err(io::Error::other)?
}

fn known_files(record: Option<&PackRecord>, added: &Added) -> HashMap<String, Known> {
    let mut known = HashMap::new();
    for file in &added.files {
        let origin = ContentOrigin::Added {
            source: file.source.clone(),
            added_at: file.added_at,
        };
        let known_file = Known {
            origin,
            size: file.size,
            sha1: file.sha1,
        };
        known.insert(key(&file.path), known_file);
    }
    for file in record
        .map(|record| record.files.as_slice())
        .unwrap_or_default()
    {
        let project = file.project_id.map(ProjectKey::curseforge);
        let replaced_by = file
            .file_id
            .and_then(|file_id| added.choice_for(project.as_ref(), file_id))
            .and_then(|choice| choice.replaced_by.as_ref())
            .map(|replacement| replacement.file_id.clone());
        let origin = ContentOrigin::Pack {
            file_id: file.file_id,
            project_id: file.project_id,
            source: file.source.clone(),
            replaced_by,
            matched: None,
        };
        let known_file = Known {
            origin,
            size: file.file.size,
            sha1: file.file.sha1,
        };
        known.insert(key(&file.file.path), known_file);
    }
    known
}

fn scan(instance: &Path, known: &HashMap<String, Known>) -> io::Result<Vec<ContentEntry>> {
    let mut entries: Vec<ContentEntry> = Vec::new();
    let mut claims: HashMap<String, Vec<Claim>> = HashMap::new();
    for folder in FOLDERS {
        let found = match std::fs::read_dir(instance.join(folder.name())) {
            Ok(found) => found,
            Err(error) if is_gone(&error) => continue,
            Err(error) => return Err(error),
        };
        for entry in found {
            let entry = entry?;
            let on_disk = entry.path();
            let file_name = entry.file_name().to_string_lossy().into_owned();
            let (kind, size) = match looked_at(&on_disk) {
                Ok(looked) => looked,
                Err(error) if is_gone(&error) => continue,
                Err(error) => return Err(error),
            };
            let found = Found {
                folder,
                on_disk,
                file_name,
                kind,
                size,
            };
            let Some((entry, claim)) = found.into_entry(known, entries.len()) else {
                continue;
            };
            if let Some((record_key, claim)) = claim {
                claims.entry(record_key).or_default().push(claim);
            }
            entries.push(entry);
        }
    }
    for (record_key, claims) in claims.iter().filter(|(_, claims)| claims.len() > 1) {
        let recorded = recorded_one(claims, &known[record_key]);
        for claim in claims.iter().filter(|claim| claim.entry != recorded) {
            entries[claim.entry].origin = ContentOrigin::ByHand;
        }
    }
    entries.sort_by_cached_key(|entry| {
        (
            entry.folder.name(),
            entry.name.to_lowercase(),
            entry.path.clone(),
        )
    });
    Ok(entries)
}

struct Found {
    folder: PackFolder,
    on_disk: PathBuf,
    file_name: String,
    kind: EntryKind,
    size: u64,
}

impl Found {
    fn into_entry(
        self,
        known: &HashMap<String, Known>,
        index: usize,
    ) -> Option<(ContentEntry, Option<(String, Claim)>)> {
        let Self {
            folder,
            on_disk,
            file_name: found,
            kind,
            size,
        } = self;
        let path = format!("{}/{found}", folder.name());
        let (name, enabled) = match found.strip_suffix(DISABLED_SUFFIX) {
            Some(name) => (name.to_owned(), false),
            None => (found.clone(), true),
        };
        let exact = key(&path);
        let twin = key(&toggled(&path));
        let recorded = [(exact, true), (twin, false)]
            .into_iter()
            .find(|(record_key, _)| known.contains_key(record_key));
        if recorded.is_none() && !is_content(folder, kind, &name) {
            return None;
        }
        let (origin, claim) = match recorded {
            Some((record_key, exact)) => {
                let claim = Claim {
                    entry: index,
                    on_disk,
                    exact,
                };
                let origin = known[&record_key].origin.clone();
                (origin, Some((record_key, claim)))
            }
            None => (ContentOrigin::ByHand, None),
        };
        let entry = ContentEntry {
            folder,
            kind,
            name,
            path,
            size,
            enabled,
            origin,
        };
        Some((entry, claim))
    }
}

fn looked_at(on_disk: &Path) -> io::Result<(EntryKind, u64)> {
    let found = std::fs::symlink_metadata(on_disk)?;
    match found.is_dir() {
        true => Ok((EntryKind::Folder, size_of(on_disk))),
        false => Ok((EntryKind::File, found.len())),
    }
}

#[cfg(test)]
mod tests;
