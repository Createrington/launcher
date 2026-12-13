use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, PoisonError,
    },
};

use launcher_auth::Auth;
use launcher_game::{
    AfterGame, Around, BackupsMade, FoundRun, Game, GameError, GameExit, GameFailure, LogShare,
    Player, Playtime, RunOver, Settings, Target, WhilePlaying,
};
use launcher_install::{InstallFailure, Installers, Instance, InstanceId, Instances};
use launcher_presence::{Activity, Presence};
use launcher_saves::{Saves, WorldsBefore};
use serde::Serialize;
use tauri::{AppHandle, Manager, State};

use super::{is_work_on, presence::shown_modpack, update, usable_instance};
use crate::{
    events::{self, EventName},
    notify, window,
};

/// Told to the window once the game has ended and its worlds are about to be backed up, so it can say so until the run ends.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub(crate) struct BackingUp {
    pub instance: InstanceId,
    pub worlds: u32,
}

struct Over {
    put_away: WhilePlaying,
    ended_well: bool,
    quiet: bool,
}

async fn back_up_played(
    app: &AppHandle,
    instance: &Instance,
    before: WorldsBefore,
    ended_badly: bool,
) -> Option<BackupsMade> {
    let teller = app.clone();
    let id = instance.id.clone();
    let starting = move |worlds| {
        let event = BackingUp {
            instance: id,
            worlds,
        };
        events::tell(&teller, EventName::BackingUp, event);
    };
    let wanted = app.state::<Arc<Settings>>().auto_backups(instance).await;
    wanted
        .take(
            &app.state::<Saves>(),
            instance,
            before,
            ended_badly,
            starting,
        )
        .await
}

async fn settle_window(app: &AppHandle, over: Over) {
    let settings = app.state::<Arc<Settings>>();
    let back_after_game = settings.during_game().await.back_after_game;
    window::settle_after_game(app, |window| {
        let still_busy = is_work_on(app) || update::is_downloading(app);
        if still_busy && over.ended_well && window.still_hidden {
            log::info!(
                "the launcher stays after the game: a run of an instance, a change of a world or the download of an update is still on"
            );
        }
        AfterGame::of(RunOver {
            put_away: over.put_away,
            ended_well: over.ended_well,
            quiet: over.quiet,
            back_after_game,
            closed_by_player: window.closed_by_player,
            still_hidden: window.still_hidden,
            still_busy,
        })
    });
}

pub(crate) async fn follow_found(app: AppHandle, found: FoundRun) {
    let game = app.state::<Game>();
    let id = found.instance.clone();
    match found.is_on() {
        true => log::info!("the game of {id} still runs from before this launcher started"),
        false => log::info!("the game of {id} ended while no launcher ran"),
    }
    match app.state::<Instances>().find(&id).await {
        Ok(instance) => {
            let installer = app.state::<Installers>().of(&instance);
            let shown = Mutex::new(None);
            let on_window = || {
                let modpack = shown_modpack(&instance);
                let playing = app
                    .state::<Presence>()
                    .play(Activity::playing(&modpack, None));
                *shown.lock().unwrap_or_else(PoisonError::into_inner) = Some(playing);
            };
            let after = |before, ended_badly| back_up_played(&app, &instance, before, ended_badly);
            let made = game
                .follow_found(found, &instance, installer.profile(), on_window, after)
                .await;
            if let Some(BackupsMade {
                problem: Some(problem),
                ..
            }) = made
            {
                log::warn!("a world of {id} was not backed up after its game: {problem}");
            }
        }
        Err(error) => {
            log::warn!("the game of {id} is not followed, its instance was not found: {error}");
            game.wait_out(found).await;
        }
    }
    let over = Over {
        put_away: WhilePlaying::Open,
        ended_well: true,
        quiet: false,
    };
    settle_window(&app, over).await;
}

#[tauri::command]
pub(crate) async fn game_start(
    instance: InstanceId,
    server: Option<String>,
    world: Option<String>,
    quiet: Option<bool>,
    app: AppHandle,
    instances: State<'_, Instances>,
    game: State<'_, Game>,
) -> Result<GameExit, GameFailure> {
    let last = || game.last_start(&instance).map(|start| start.number);
    let before = last();
    let playing = played(&instance, server, world, quiet, &app, &instances, &game);
    let exit = Box::pin(playing).await;
    if let Err(failure) = &exit {
        let refused_before_the_game = last() == before;
        if refused_before_the_game {
            game.note_not_started(&instance, &failure.message);
        }
    }
    exit
}

async fn played(
    instance: &InstanceId,
    server: Option<String>,
    world: Option<String>,
    quiet: Option<bool>,
    app: &AppHandle,
    instances: &Instances,
    game: &Game,
) -> Result<GameExit, GameFailure> {
    let auth = app.state::<Auth>();
    let installers = app.state::<Installers>();
    let saves = app.state::<Saves>();
    let settings = app.state::<Arc<Settings>>();
    let instance = usable_instance(instance, instances).await?;
    let target = Target::checked(&instance, server, world, &saves)
        .await
        .map_err(GameError::from)?;
    let allowed = || {
        installers.game_allowed(&instance)?;
        if update::is_replacing(app) {
            return Err(GameError::LauncherUpdating);
        }
        match saves.is_changing(&instance.id) {
            true => Err(GameError::WorldInUse),
            false => Ok(()),
        }
    };
    allowed()?;
    let player = Player::from(auth.player().await?);
    let installer = installers.of(&instance);
    let profile = installer.profile().await.map_err(GameError::from)?;
    let presence = app.state::<Presence>();
    let during = settings.during_game().await;
    let put_away = AtomicBool::new(false);
    let shown = Mutex::new(None);
    let joined = target.as_ref().and_then(Target::server);
    let on_window = || {
        let away = window::put_away(app, during.while_playing);
        put_away.store(away, Ordering::Relaxed);
        let modpack = shown_modpack(&instance);
        let playing = presence.play(Activity::playing(&modpack, joined));
        *shown.lock().unwrap_or_else(PoisonError::into_inner) = Some(playing);
    };
    let around = Around {
        before: || saves.worlds_before(&instance),
        after: |before, ended_badly| back_up_played(app, &instance, before, ended_badly),
    };
    let exit = game
        .play_when(
            &instance,
            &profile,
            player,
            target.as_ref(),
            allowed,
            on_window,
            around,
        )
        .await;
    drop(shown);
    let was_in_front = notify::is_in_front(app);
    let over = Over {
        put_away: match put_away.load(Ordering::Relaxed) {
            true => during.while_playing,
            false => WhilePlaying::Open,
        },
        ended_well: matches!(&exit, Ok(exit) if !exit.has_crashed()),
        quiet: quiet.unwrap_or(false),
    };
    settle_window(app, over).await;
    if matches!(&exit, Ok(exit) if exit.has_crashed()) {
        notify::crashed(app, &instance.name, was_in_front).await;
    }
    Ok(exit?)
}

#[tauri::command]
pub(crate) fn game_status(instance: InstanceId, game: State<'_, Game>) -> bool {
    game.is_running(&instance)
}

#[tauri::command]
pub(crate) fn game_running(game: State<'_, Game>) -> Option<InstanceId> {
    game.running()
}

#[tauri::command]
pub(crate) fn game_stop(instance: InstanceId, game: State<'_, Game>) -> bool {
    game.stop(&instance)
}

#[tauri::command]
pub(crate) async fn game_last_played(
    instances: State<'_, Instances>,
    settings: State<'_, Arc<Settings>>,
) -> Result<HashMap<InstanceId, u64>, InstallFailure> {
    let mut played = HashMap::new();
    for instance in instances.list().await? {
        if let Some(at) = settings.last_played(&instance).await {
            played.insert(instance.id, at);
        }
    }
    Ok(played)
}

#[tauri::command]
pub(crate) async fn game_playtime(
    instance: InstanceId,
    instances: State<'_, Instances>,
    settings: State<'_, Arc<Settings>>,
) -> Result<Playtime, InstallFailure> {
    let instance = instances.find(&instance).await?;
    Ok(settings.playtime(&instance).await)
}

#[tauri::command]
pub(crate) async fn log_share(
    instance: InstanceId,
    instances: State<'_, Instances>,
    game: State<'_, Game>,
    share: State<'_, LogShare>,
) -> Result<String, GameFailure> {
    let instance = usable_instance(&instance, &instances).await?;
    Ok(game.share_log(&instance, &share).await?)
}
