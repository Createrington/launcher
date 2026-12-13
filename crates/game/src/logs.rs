use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
};

use launcher_install::Instance;
use serde::Serialize;

/// Where the game keeps its own logs in an instance, the sessions before the last one archived.
pub(crate) const GAME_LOGS_DIR: &str = "logs";
const ARCHIVED_LOG_SUFFIX: &str = ".log.gz";
const ROTATED_LOG_SUFFIXES: [&str; 2] = [".log", ".bak"];

/// The folder the game of an instance writes its own logs to: the log of its last session and the earlier ones.
pub fn game_logs_folder(instance: &Instance) -> PathBuf {
    instance.folder().join(GAME_LOGS_DIR)
}

/// What the log folder holds, in bytes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS), ts(export))]
pub struct LogsUsage {
    /// The launcher's log folder: its own log and the output of each modpack's game. The game's own logs inside a modpack's folder count as the modpack's.
    pub total: u64,
    /// What removing the old logs would free: the folder's earlier files, and the game's archived logs inside each modpack's folder.
    pub old: u64,
}

/// The logs that may go: everything in the folder but the files in `kept`, and the game's archived logs in each folder of `archives`.
pub(crate) struct OldLogs {
    pub folder: PathBuf,
    pub kept: HashSet<PathBuf>,
    pub archives: Vec<PathBuf>,
}

impl OldLogs {
    fn list(&self) -> Vec<(PathBuf, u64)> {
        let mut old: Vec<_> = files(&self.folder)
            .into_iter()
            .filter(|(path, _)| {
                !self.kept.contains(path) && ends_with_any(path, &ROTATED_LOG_SUFFIXES)
            })
            .collect();
        for folder in &self.archives {
            old.extend(
                files(folder)
                    .into_iter()
                    .filter(|(path, _)| ends_with_any(path, &[ARCHIVED_LOG_SUFFIX])),
            );
        }
        old
    }
}

pub(crate) fn usage(old: &OldLogs) -> LogsUsage {
    LogsUsage {
        total: files(&old.folder).iter().map(|(_, size)| size).sum(),
        old: old.list().iter().map(|(_, size)| size).sum(),
    }
}

/// Removes the old logs and answers the bytes freed. One that cannot go is left with a line in the log.
pub(crate) fn remove(old: &OldLogs) -> u64 {
    let mut freed = 0;
    for (path, size) in old.list() {
        match fs::remove_file(&path) {
            Ok(()) => freed += size,
            Err(error) => log::warn!("could not remove {}: {error}", path.display()),
        }
    }
    freed
}

fn files(folder: &Path) -> Vec<(PathBuf, u64)> {
    let Ok(entries) = fs::read_dir(folder) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| {
            let metadata = entry.metadata().ok()?;
            metadata.is_file().then(|| (entry.path(), metadata.len()))
        })
        .collect()
}

fn ends_with_any(path: &Path, suffixes: &[&str]) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| suffixes.iter().any(|suffix| name.ends_with(suffix)))
}

#[cfg(test)]
mod tests {
    use launcher_testing::Scratch;

    use super::*;

    fn written(path: &Path, bytes: usize) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, vec![0; bytes]).unwrap();
    }

    #[test]
    fn the_latest_logs_stay_and_the_earlier_ones_go() {
        let dir = Scratch::new("old-logs");
        let folder = dir.join("logs");
        written(&folder.join("launcher.log"), 100);
        written(&folder.join("launcher_2026-01-01.log"), 20);
        written(&folder.join("launcher_2026-01-01.log.bak"), 3);
        written(&folder.join("game-Pack.log"), 50);
        written(&folder.join("game-Pack.previous.log"), 40);
        written(&folder.join("game-Gone.log"), 7);
        written(&folder.join("launcher-staging.port"), 1);
        let archives = dir.join("Pack").join("logs");
        written(&archives.join("latest.log"), 30);
        written(&archives.join("2026-01-01-1.log.gz"), 8);
        written(&archives.join("2026-01-01-2.log.gz"), 9);
        let old = OldLogs {
            folder: folder.clone(),
            kept: HashSet::from([folder.join("launcher.log"), folder.join("game-Pack.log")]),
            archives: vec![archives.clone()],
        };

        assert_eq!(
            usage(&old),
            LogsUsage {
                total: 221,
                old: 87,
            }
        );
        assert_eq!(remove(&old), 87);

        let mut left: Vec<_> = files(&folder)
            .into_iter()
            .chain(files(&archives))
            .map(|(path, _)| path.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        left.sort();
        assert_eq!(
            left,
            [
                "game-Pack.log",
                "latest.log",
                "launcher-staging.port",
                "launcher.log"
            ]
        );
        assert_eq!(usage(&old), LogsUsage { total: 151, old: 0 });
    }
}
