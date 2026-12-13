use std::{
    collections::HashSet,
    io,
    path::{Path, PathBuf},
    process::Stdio,
};

use launcher_core::files::{blocking, blocking_or_none, missing_is_fine};
use launcher_install::Instance;
use tokio::{
    fs::{self, File},
    io::AsyncWriteExt,
};

use super::Game;
use crate::{
    log_lines::{self, LinesAsked, LogFile, LogLines},
    logs::{self, LogsUsage, OldLogs},
    mask::Mask,
    share::{LogShare, ShareError},
};

const LOG_PREFIX: &str = "game-";
const LOG_SUFFIX: &str = "log";
const PREVIOUS_LOG_SUFFIX: &str = "previous.log";
/// The launcher's own log, as the log plugin of the window names it.
pub(super) const LAUNCHER_LOG: &str = "launcher.log";

/// A run of an instance's game whose output the launcher keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Run {
    Last,
    /// The one before the last.
    Previous,
}

impl Game {
    /// Uploads the output of the last run of this instance and answers with the address it can be read at.
    pub async fn share_log(
        &self,
        instance: &Instance,
        share: &LogShare,
    ) -> Result<String, ShareError> {
        share.share(&self.log_of(instance)).await
    }

    /// The file the launcher keeps what the game of this instance printed in a run in. `None` when no such run left its output.
    pub async fn log_file(&self, instance: &Instance, run: Run) -> io::Result<Option<LogFile>> {
        let log = self.log_of_run(instance, run);
        blocking(|lost| lost, move || found(LogFile::at(log))).await
    }

    /// Lines of what the game of this instance printed in a run, masked as a shared log is. `None` when no such run left its output.
    pub async fn log_lines(
        &self,
        instance: &Instance,
        run: Run,
        asked: LinesAsked,
        mask: &Mask,
    ) -> io::Result<Option<LogLines>> {
        let log = self.log_of_run(instance, run);
        let mask = mask.clone();
        blocking(
            |lost| lost,
            move || found(log_lines::read(&log, &asked, &mask)),
        )
        .await
    }

    fn log_of_run(&self, instance: &Instance, run: Run) -> PathBuf {
        match run {
            Run::Last => self.log_of(instance),
            Run::Previous => self.log_of(instance).with_extension(PREVIOUS_LOG_SUFFIX),
        }
    }

    /// Uploads the launcher's own log, as `share_log` does a game's, and answers with the address it can be read at.
    pub async fn share_launcher_log(&self, share: &LogShare) -> Result<String, ShareError> {
        share.share(&self.logs.join(LAUNCHER_LOG)).await
    }

    /// Deletes the output the game of this instance left behind. For an instance that is gone.
    pub async fn remove_logs(&self, instance: &Instance) {
        let log = self.log_of(instance);
        for file in [log.with_extension(PREVIOUS_LOG_SUFFIX), log] {
            if let Err(error) = missing_is_fine(fs::remove_file(&file).await) {
                log::warn!("could not remove {}: {error}", file.display());
            }
        }
    }

    /// What the log folder holds, with what `remove_old_logs` would free.
    pub async fn logs_usage(&self, instances: &[Instance]) -> LogsUsage {
        let old = self.old_logs(instances);
        blocking_or_none("measuring the logs", move || logs::usage(&old))
            .await
            .unwrap_or_default()
    }

    /// Deletes the earlier logs: the launcher's rotated ones, the output of the games before the last and of modpacks that are gone, and the game's own archived logs in each modpack whose game is not running. Answers the bytes freed.
    pub async fn remove_old_logs(&self, instances: &[Instance]) -> u64 {
        let old = self.old_logs(instances);
        blocking_or_none("removing the earlier logs", move || logs::remove(&old))
            .await
            .unwrap_or_default()
    }

    fn old_logs(&self, instances: &[Instance]) -> OldLogs {
        let mut kept = HashSet::from([self.logs.join(LAUNCHER_LOG)]);
        let mut archives = Vec::new();
        for instance in instances {
            let log = self.log_of(instance);
            if self.is_running(&instance.id) {
                kept.insert(log.with_extension(PREVIOUS_LOG_SUFFIX));
            } else {
                archives.push(instance.folder().join(logs::GAME_LOGS_DIR));
            }
            kept.insert(log);
        }
        OldLogs {
            folder: self.logs.clone(),
            kept,
            archives,
        }
    }

    pub(super) fn log_of(&self, instance: &Instance) -> PathBuf {
        let name = format!("{LOG_PREFIX}{}.{LOG_SUFFIX}", instance.folder_name());
        self.logs.join(name)
    }
}

fn found<T>(read: io::Result<T>) -> io::Result<Option<T>> {
    match read {
        Ok(read) => Ok(Some(read)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

pub(super) async fn open_log(log: &Path, headline: &str) -> (Stdio, Stdio) {
    let kept = fs::rename(log, log.with_extension(PREVIOUS_LOG_SUFFIX)).await;
    if let Err(error) = kept.as_ref().map_err(io::Error::kind) {
        if error != io::ErrorKind::NotFound {
            log::warn!("could not keep the game log of the run before: {error}");
        }
    }
    match create_log(log, headline).await {
        Ok(streams) => streams,
        Err(error) => {
            log::warn!("the game runs without a log file: {error}");
            (Stdio::null(), Stdio::null())
        }
    }
}

async fn create_log(log: &Path, headline: &str) -> io::Result<(Stdio, Stdio)> {
    if let Some(folder) = log.parent() {
        fs::create_dir_all(folder).await?;
    }
    let mut file = File::create(log).await?;
    file.write_all(format!("{headline}\n").as_bytes()).await?;
    file.flush().await?;
    let file = file.into_std().await;
    Ok((file.try_clone()?.into(), file.into()))
}
