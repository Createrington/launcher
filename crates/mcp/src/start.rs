use std::time::Duration;

use launcher_api::{AppContent, PackSource};
use launcher_core::time::seconds_now;
use launcher_game::{CrashCause, GameEnd, LastStart, StartState};
use launcher_install::{Instance, InstanceId};
use serde_json::{json, Value};
use tokio::time::{sleep, timeout, Instant};

use crate::{
    asked::{OfInstance, StatusOf},
    launcher::{Launcher, Unanswered},
    permission::{Asking, Player},
};

/// How long a call waits for the game it started: the window checks the instance first and brings what it lacks.
pub(crate) const STARTS_WITHIN: Duration = Duration::from_secs(600);
/// The most seconds a call waits for a game that runs to end.
pub(crate) const MOST_WAITED: u64 = 300;
const BEGINS_WITHIN: Duration = Duration::from_secs(30);
const LOOKED_EVERY: Duration = Duration::from_millis(250);
const TOOL: &str = "game_start";
const RUNS_ALREADY: &str = "The game of this instance already runs. game_status tells how it goes.";
const ANOTHER_RUNS: &str = "The game of another instance runs, and one game runs at a time. instances_list tells which one.";
const NOT_BEGUN: &str = "The player allowed it, but the launcher has not started the game so far. Its window tells the player why: ask them what it says. Where the window only waits, for the player to sign in or for an update of the launcher, the game starts once that is done: game_status tells when it runs.";
const STILL_PREPARING: &str = "The player allowed it, and the launcher is still preparing the instance. game_status tells when its game runs.";

impl<A: PackSource + AppContent, P: Player> Launcher<'_, A, P> {
    /// Starts the game of an instance once the player allowed this start in the window, and answers how far it came: the window starts it, as it does for a shortcut, so no check of its Play button is passed by.
    pub(crate) async fn game_started(&self, of: OfInstance) -> Result<Value, Unanswered> {
        let instance = self.instances.find(&of.instance).await?;
        self.free_to_start(&instance)?;
        let asking = Asking::to_start(instance.name.clone());
        if let Some(refusal) = self.declined(TOOL, asking).await {
            return Err(Unanswered(refusal.to_owned()));
        }
        // The question may have waited for the player for minutes: a game can have started since, and ended.
        self.free_to_start(&instance)?;
        let before = self.last_number(&instance.id);
        self.window.play(&instance.id);
        let start = self.begun(&instance.id, before).await?;
        Ok(self.status(&instance.id, Some(&start)))
    }

    /// Whether the game of an instance runs and how its last start went, after waiting for a game that runs as long as the call asks.
    pub(crate) async fn game_status(&self, of: StatusOf) -> Result<Value, Unanswered> {
        let instance = self.instances.find(&of.instance).await?;
        let id = &instance.id;
        let wait = u64::from(of.wait_seconds.unwrap_or(0)).min(MOST_WAITED);
        let mut running = self.game.running_changes();
        let ended = running.wait_for(|running| running.as_ref() != Some(id));
        // Whether it ended in time shows in what is told.
        let _ = timeout(Duration::from_secs(wait), ended).await;
        Ok(self.status(id, self.game.last_start(id).as_ref()))
    }

    /// What `game_status` tells of an instance.
    pub(crate) fn status(&self, id: &InstanceId, start: Option<&LastStart>) -> Value {
        json!({
            "running": self.game.is_running(id),
            "last_start": start.map(|start| last_start(start, seconds_now())),
        })
    }

    fn free_to_start(&self, instance: &Instance) -> Result<(), Unanswered> {
        match self.game.running() {
            Some(running) if running == instance.id => Err(Unanswered(RUNS_ALREADY.to_owned())),
            Some(_) => Err(Unanswered(ANOTHER_RUNS.to_owned())),
            None => Ok(()),
        }
    }

    fn last_number(&self, id: &InstanceId) -> Option<u64> {
        self.game.last_start(id).map(|start| start.number)
    }

    async fn begun(&self, id: &InstanceId, before: Option<u64>) -> Result<LastStart, Unanswered> {
        let asked = Instant::now();
        let mut idle_since = asked;
        loop {
            sleep(LOOKED_EVERY).await;
            let start = self.game.last_start(id);
            match start.filter(|start| Some(start.number) != before) {
                Some(LastStart {
                    state: StartState::NotStarted { why },
                    ..
                }) => {
                    log::info!("the game an AI client asked for was not started: {why}");
                    return Err(Unanswered(format!("The game was not started: {why}")));
                }
                Some(start) if start.state != StartState::Starting => return Ok(start),
                Some(_) => {}
                None if self.installers.status(id).running => idle_since = Instant::now(),
                None if idle_since.elapsed() > BEGINS_WITHIN => {
                    log::info!("the window did not start the game an AI client asked for");
                    return Err(Unanswered(NOT_BEGUN.to_owned()));
                }
                None => {}
            }
            if asked.elapsed() > STARTS_WITHIN {
                return Err(Unanswered(STILL_PREPARING.to_owned()));
            }
        }
    }
}

fn last_start(start: &LastStart, now: u64) -> Value {
    let state = match &start.state {
        StartState::Starting => "starting",
        StartState::Running => "running",
        StartState::NotStarted { .. } => "not_started",
        StartState::Ended { end, .. } => match end {
            GameEnd::Closed => "closed",
            GameEnd::Stopped => "stopped",
            GameEnd::Crashed { .. } => "crashed",
        },
    };
    let (ended, crash) = match &start.state {
        StartState::Ended { at, end } => (Some(*at), Some(end)),
        _ => (None, None),
    };
    let (exit_code, cause) = match crash {
        Some(GameEnd::Crashed { code, cause }) => (*code, cause.as_ref()),
        _ => (None, None),
    };
    let why = match &start.state {
        StartState::NotStarted { why } => Some(why),
        _ => None,
    };
    json!({
        "state": state,
        "started_seconds_ago": now.saturating_sub(start.at),
        "ended_seconds_ago": ended.map(|ended| now.saturating_sub(ended)),
        "exit_code": exit_code,
        "known_cause": cause.map(known_cause),
        "why": why,
    })
}

fn known_cause(cause: &CrashCause) -> String {
    match cause {
        CrashCause::OutOfMemory => "The game used up the memory it was given.".to_owned(),
        CrashCause::BadFlag { flag: Some(flag) } => {
            format!("Java refused to start with the flag {flag}, which the player set.")
        }
        CrashCause::BadFlag { flag: None } => {
            "Java refused to start with the flags the player set.".to_owned()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn started(state: StartState) -> LastStart {
        LastStart {
            number: 4,
            at: 1_000,
            state,
        }
    }

    #[test]
    fn a_start_is_told_with_how_far_it_came_and_only_what_that_state_has() {
        let running = last_start(&started(StartState::Running), 1_090);
        assert_eq!(running["state"], "running");
        assert_eq!(running["started_seconds_ago"], 90);
        assert!(running["ended_seconds_ago"].is_null());
        assert!(running["exit_code"].is_null());

        let crashed = StartState::Ended {
            at: 1_060,
            end: GameEnd::Crashed {
                code: Some(1),
                cause: Some(CrashCause::OutOfMemory),
            },
        };
        let crashed = last_start(&started(crashed), 1_090);
        assert_eq!(crashed["state"], "crashed");
        assert_eq!(crashed["ended_seconds_ago"], 30);
        assert_eq!(crashed["exit_code"], 1);
        assert_eq!(
            crashed["known_cause"],
            "The game used up the memory it was given."
        );

        for (end, state) in [(GameEnd::Closed, "closed"), (GameEnd::Stopped, "stopped")] {
            let ended = last_start(&started(StartState::Ended { at: 1_001, end }), 1_090);
            assert_eq!(ended["state"], state);
            assert!(ended["exit_code"].is_null());
        }

        let why = "Could not start the game.".to_owned();
        let unstarted = last_start(&started(StartState::NotStarted { why }), 1_090);
        assert_eq!(unstarted["state"], "not_started");
        assert_eq!(unstarted["why"], "Could not start the game.");
        assert!(unstarted["ended_seconds_ago"].is_null());
    }
}
