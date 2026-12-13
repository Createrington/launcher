use std::{
    collections::HashMap,
    sync::{Mutex, MutexGuard, PoisonError},
};

use launcher_core::time::seconds_now;
use launcher_install::InstanceId;

use super::{Game, GameEnd};

/// The last start of the game of an instance, as the launcher keeps it until it closes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LastStart {
    /// Counted over every start this launcher made, which tells two starts of one instance apart.
    pub number: u64,
    /// In seconds since 1970.
    pub at: u64,
    pub state: StartState,
}

/// How far a start of the game came.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StartState {
    /// The launcher prepares the game: its settings, the pre-launch command.
    Starting,
    /// The game's process runs.
    Running,
    /// The game ran, and ended at `at`, in seconds since 1970.
    Ended { at: u64, end: GameEnd },
    /// The game was not started. `why` says it in words.
    NotStarted { why: String },
}

impl StartState {
    /// Whether the start is still on its way or its game still runs.
    pub fn is_on(&self) -> bool {
        matches!(self, Self::Starting | Self::Running)
    }
}

#[derive(Default)]
pub(super) struct Starts {
    kept: Mutex<Kept>,
}

#[derive(Default)]
struct Kept {
    count: u64,
    last: HashMap<InstanceId, LastStart>,
}

impl Starts {
    pub(super) fn begin(&self, id: &InstanceId, state: StartState) {
        let mut kept = self.kept();
        kept.count += 1;
        let start = LastStart {
            number: kept.count,
            at: seconds_now(),
            state,
        };
        kept.last.insert(id.clone(), start);
    }

    pub(super) fn reach(&self, id: &InstanceId, state: StartState) {
        if let Some(start) = self.kept().last.get_mut(id) {
            start.state = state;
        }
    }

    fn last(&self, id: &InstanceId) -> Option<LastStart> {
        self.kept().last.get(id).cloned()
    }

    fn kept(&self) -> MutexGuard<'_, Kept> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Game {
    /// The last start of this instance's game since the launcher opened, with how far it came. `None` when there was none, also for a game a launcher before this one started.
    pub fn last_start(&self, id: &InstanceId) -> Option<LastStart> {
        self.starts.last(id)
    }

    /// Keeps a start of this instance's game that was refused before `play_when` was asked, with why. Passed over while a start of the instance is on: that one says itself how it ends.
    pub fn note_not_started(&self, id: &InstanceId, why: &str) {
        if self.last_start(id).is_some_and(|last| last.state.is_on()) {
            return;
        }
        let why = why.to_owned();
        self.starts.begin(id, StartState::NotStarted { why });
    }
}
