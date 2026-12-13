use std::{
    fmt,
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use launcher_auth::SignedInPlayer;
use launcher_install::InstanceId;
use serde::Serialize;
use tokio::sync::{watch, Notify};

use crate::{
    backups::BackupsMade, crash::CrashCause, hooks::HookFailure, run_note::RunNotes,
    settings::Settings, window,
};

mod command_line;
mod diagnostics;
mod follow;
mod found;
mod gates;
mod launch;
mod log_files;
mod run;
mod starts;

pub use found::FoundRun;
pub use log_files::Run;
pub use starts::{LastStart, StartState};

const PLAYTIME_SAVE: Duration = Duration::from_secs(300);

/// Who plays. The access token is handed to the game and to nothing else.
#[derive(Clone)]
pub struct Player {
    pub name: String,
    pub uuid: String,
    pub access_token: String,
}

impl fmt::Debug for Player {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Player")
            .field("name", &self.name)
            .field("uuid", &self.uuid)
            .finish_non_exhaustive()
    }
}

impl From<SignedInPlayer> for Player {
    fn from(player: SignedInPlayer) -> Self {
        Self {
            name: player.profile.name,
            uuid: player.profile.uuid,
            access_token: player.access_token,
        }
    }
}

/// How the game itself ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS), ts(export))]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum GameEnd {
    /// The game ended without an error code: the player closed it.
    Closed,
    /// The player stopped the game through the launcher, or the launch before the game had started.
    Stopped,
    /// The game ended with the error code `code` or was killed, and not by the player's Stop. `cause` is why, when its output says so.
    Crashed {
        code: Option<i32>,
        cause: Option<CrashCause>,
    },
}

/// How a run of the game ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct GameExit {
    pub end: GameEnd,
    /// The post-exit command failed. The run of the game itself is as `end` says.
    pub post_exit: Option<HookFailure>,
    /// The worlds played were backed up once the game had ended. `None` when none was, or when the backups are off.
    pub backups: Option<BackupsMade>,
}

impl GameExit {
    pub fn has_crashed(&self) -> bool {
        matches!(self.end, GameEnd::Crashed { .. })
    }

    fn stopped_early() -> Self {
        Self {
            end: GameEnd::Stopped,
            post_exit: None,
            backups: None,
        }
    }
}

/// Steps the launcher runs around the game process, as `play_when` takes them: `before` once the pre-launch command has run and just before the game starts, which answers the worlds as they are, `after` once the game has ended and before the post-exit command, with those worlds and whether the game crashed or was stopped. What `after` answers goes on the exit.
pub struct Around<Before, After> {
    pub before: Before,
    pub after: After,
}

/// Starts the game of an instance, follows it until it ends and keeps the output its runs leave behind. One game runs at a time, whichever instance it belongs to.
pub struct Game {
    settings: Arc<Settings>,
    logs: PathBuf,
    notes: RunNotes,
    playing: Mutex<Option<Running>>,
    running: watch::Sender<Option<InstanceId>>,
    starts: starts::Starts,
    has_window: fn(&[u32]) -> bool,
    playtime_save: Duration,
}

struct Running {
    id: InstanceId,
    stop: Arc<Notify>,
}

struct Playing<'a>(&'a Game);

impl Drop for Playing<'_> {
    fn drop(&mut self) {
        let mut playing = self.0.playing();
        *playing = None;
        self.0.running.send_replace(None);
    }
}

impl Game {
    /// `settings` say how a game starts, `logs` is the folder the game's output goes to, one file per instance.
    pub fn new(settings: Arc<Settings>, logs: impl Into<PathBuf>) -> Self {
        Self {
            settings,
            logs: logs.into(),
            notes: RunNotes::default(),
            playing: Mutex::new(None),
            running: watch::Sender::new(None),
            starts: starts::Starts::default(),
            has_window: window::has_window,
            playtime_save: PLAYTIME_SAVE,
        }
    }

    /// Notes the run that is going on in the file at `path`, for `find_run` of a launcher that starts next to it.
    pub fn noting_runs_at(mut self, path: impl Into<PathBuf>) -> Self {
        self.notes = RunNotes::at(path.into());
        self
    }

    #[cfg(test)]
    fn seeing_windows(mut self, has_window: fn(&[u32]) -> bool) -> Self {
        self.has_window = has_window;
        self
    }

    #[cfg(test)]
    fn saving_playtime_every(mut self, every: Duration) -> Self {
        self.playtime_save = every;
        self
    }

    /// Whether the game that is running, if any, is the one of the instance with this ID.
    pub fn is_running(&self, id: &InstanceId) -> bool {
        self.playing().as_ref().is_some_and(|run| run.id == *id)
    }

    /// Whether a game is running, of whichever instance.
    pub fn is_any_running(&self) -> bool {
        self.playing().is_some()
    }

    /// The instance whose game is running, if one is.
    pub fn running(&self) -> Option<InstanceId> {
        self.playing().as_ref().map(|run| run.id.clone())
    }

    /// `running` as it changes: when a game counts as running, which is before its process starts, and when its run has ended, after the backups and the post-exit command.
    pub fn running_changes(&self) -> watch::Receiver<Option<InstanceId>> {
        self.running.subscribe()
    }

    /// Ends the running game when it is the one of this instance. Answers whether there was one to end; `play` then returns with `GameEnd::Stopped`.
    pub fn stop(&self, id: &InstanceId) -> bool {
        let playing = self.playing();
        let Some(run) = playing.as_ref().filter(|run| run.id == *id) else {
            return false;
        };
        run.stop.notify_one();
        true
    }

    /// Counts the game of this instance as running until the answer is dropped: for a test of what a running game holds off.
    #[cfg(feature = "testing")]
    pub fn counted_as_running(&self, id: &InstanceId) -> impl Sized + '_ {
        self.claim(id).map(|(playing, _)| playing)
    }

    /// Keeps a start of this instance's game as one that came to `state`: for a test of what follows a start.
    #[cfg(feature = "testing")]
    pub fn count_start(&self, id: &InstanceId, state: StartState) {
        self.starts.begin(id, state);
    }

    fn claim(&self, id: &InstanceId) -> Option<(Playing<'_>, Arc<Notify>)> {
        let mut playing = self.playing();
        if playing.is_some() {
            return None;
        }
        let stop = Arc::new(Notify::new());
        *playing = Some(Running {
            id: id.clone(),
            stop: stop.clone(),
        });
        self.running.send_replace(Some(id.clone()));
        Some((Playing(self), stop))
    }

    fn playing(&self) -> MutexGuard<'_, Option<Running>> {
        self.playing.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests;
