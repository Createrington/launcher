use std::{future::Future, sync::Arc};

use launcher_core::{files::blocking_or_none, time::seconds_now};
use launcher_install::{Instance, LaunchProfile};
use launcher_saves::WorldsBefore;
use tokio::sync::Notify;

use super::{
    follow::{past_stops, Started},
    launch::Launch,
    starts::StartState,
    Around, Game, GameEnd, GameExit, Player,
};
use crate::{
    backups::BackupsMade,
    error::GameError,
    hooks::{Hook, Ran},
    process::ProcessMark,
    run_note::RunNote,
    target::Target,
};

impl Game {
    #[cfg(test)]
    pub(crate) async fn play(
        &self,
        instance: &Instance,
        profile: &LaunchProfile,
        player: Player,
        target: Option<&Target>,
        on_window: impl FnOnce(),
    ) -> Result<GameExit, GameError> {
        self.play_when(
            instance,
            profile,
            player,
            target,
            || Ok(()),
            on_window,
            Around {
                before: || async { WorldsBefore::default() },
                after: |_, _| async { None },
            },
        )
        .await
    }

    /// Starts the game of this instance, once `allowed` lets it, and returns when it has ended. With a `target`, the game goes there instead of showing its title screen, when its version can. `on_window` is called once, when the game shows its window. `allowed` is asked after the game counts as running, so whatever it asks about and that checks `is_any_running` before it starts cannot start next to this game. The steps of `around` run while the game still counts as running: `before` once the pre-launch command has run, `after` once the game has ended and before the post-exit command.
    #[expect(
        clippy::too_many_arguments,
        reason = "the caller hands in each step of the launch where it happens, a struct would only rename them"
    )]
    pub async fn play_when<Before, After>(
        &self,
        instance: &Instance,
        profile: &LaunchProfile,
        player: Player,
        target: Option<&Target>,
        allowed: impl FnOnce() -> Result<(), GameError>,
        on_window: impl FnOnce(),
        around: Around<impl FnOnce() -> Before, impl FnOnce(WorldsBefore, bool) -> After>,
    ) -> Result<GameExit, GameError>
    where
        Before: Future<Output = WorldsBefore>,
        After: Future<Output = Option<BackupsMade>>,
    {
        let (_playing, stop) = self.claim(&instance.id).ok_or(GameError::AlreadyRunning)?;
        self.starts.begin(&instance.id, StartState::Starting);
        let played = self.played(
            instance, profile, player, target, allowed, on_window, around, stop,
        );
        let exit = played.await;
        let reached = match &exit {
            Ok(exit) => StartState::Ended {
                at: seconds_now(),
                end: exit.end.clone(),
            },
            Err(error) => StartState::NotStarted {
                why: error.to_string(),
            },
        };
        self.starts.reach(&instance.id, reached);
        exit
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "the steps of `play_when`, as it was handed them"
    )]
    async fn played<Before, After>(
        &self,
        instance: &Instance,
        profile: &LaunchProfile,
        player: Player,
        target: Option<&Target>,
        allowed: impl FnOnce() -> Result<(), GameError>,
        on_window: impl FnOnce(),
        around: Around<impl FnOnce() -> Before, impl FnOnce(WorldsBefore, bool) -> After>,
        stop: Arc<Notify>,
    ) -> Result<GameExit, GameError>
    where
        Before: Future<Output = WorldsBefore>,
        After: Future<Output = Option<BackupsMade>>,
    {
        allowed()?;
        let launch = Launch::prepare(self, instance, profile, stop.clone()).await?;
        if launch.run_hook(Hook::PreLaunch).await? == Ran::Stopped {
            return Ok(GameExit::stopped_early());
        }
        let worlds = (around.before)().await;
        let started = launch.spawn(player, target).await?;
        self.starts.reach(&instance.id, StartState::Running);
        self.note_run(instance, &started, &worlds).await;
        let ended = launch.follow(started, on_window).await;
        let backups = match &ended {
            Ok(end) => {
                let after = (around.after)(worlds, *end != GameEnd::Closed);
                past_stops(&stop, after).await
            }
            Err(_) => None,
        };
        self.notes.clear().await;
        let end = ended?;
        let post_exit = launch.run_hook(Hook::PostExit).await.err();
        Ok(GameExit {
            end,
            post_exit,
            backups,
        })
    }

    async fn note_run(&self, instance: &Instance, started: &Started, worlds: &WorldsBefore) {
        let Some(id) = started.id() else {
            return;
        };
        let mark = move || ProcessMark::of(id);
        let marked = blocking_or_none("the look when the game started", mark).await;
        let Some(process) = marked.flatten() else {
            return;
        };
        let note = RunNote {
            instance: instance.id.clone(),
            process,
            worlds: worlds.clone(),
        };
        self.notes.write(note).await;
    }
}
