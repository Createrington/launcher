use launcher_auth::Auth;
use launcher_game::Game;
use launcher_install::{Installers, RunsChange};
use serde::Serialize;
use tauri::{async_runtime::spawn, AppHandle, Emitter, Manager};
use tokio::sync::watch;

/// What the window is told without asking, by the name it listens for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "kebab-case")]
pub(crate) enum EventName {
    InstallStatus,
    DownloadsRunning,
    GameRunning,
    SignInStep,
    UpdateProgress,
    BackingUp,
    LaunchRequest,
    Membership,
    AiClientAsks,
}

impl EventName {
    const fn name(self) -> &'static str {
        match self {
            Self::InstallStatus => "install-status",
            Self::DownloadsRunning => "downloads-running",
            Self::GameRunning => "game-running",
            Self::SignInStep => "sign-in-step",
            Self::UpdateProgress => "update-progress",
            Self::BackingUp => "backing-up",
            Self::LaunchRequest => "launch-request",
            Self::Membership => "membership",
            Self::AiClientAsks => "ai-client-asks",
        }
    }
}

pub(crate) fn tell<T: Serialize + Clone>(app: &AppHandle, event: EventName, payload: T) -> bool {
    let name = event.name();
    match app.emit(name, payload) {
        Ok(()) => true,
        Err(error) => {
            log::warn!("the window could not be told about {name}: {error}");
            false
        }
    }
}

async fn forward<T>(app: AppHandle, event: EventName, mut changes: watch::Receiver<T>)
where
    T: Serialize + Clone + Send + Sync,
{
    while changes.changed().await.is_ok() {
        let now = changes.borrow_and_update().clone();
        tell(&app, event, now);
    }
}

pub(crate) async fn forward_known<T>(
    app: AppHandle,
    event: EventName,
    mut changes: watch::Receiver<Option<T>>,
) where
    T: Serialize + Clone + Send + Sync,
{
    while changes.changed().await.is_ok() {
        let now = changes.borrow_and_update().clone();
        if let Some(known) = now {
            tell(&app, event, known);
        }
    }
}

pub(crate) fn start(app: &AppHandle) {
    spawn(forward(
        app.clone(),
        EventName::SignInStep,
        app.state::<Auth>().step_changes(),
    ));
    spawn(forward(
        app.clone(),
        EventName::GameRunning,
        app.state::<Game>().running_changes(),
    ));
    let app = app.clone();
    spawn(async move {
        let installers = app.state::<Installers>();
        let told = |change| {
            match change {
                RunsChange::Status(status) => tell(&app, EventName::InstallStatus, status),
                RunsChange::Downloads(downloads) => {
                    tell(&app, EventName::DownloadsRunning, downloads)
                }
            };
        };
        installers.follow(told).await;
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [EventName; 8] = [
        EventName::InstallStatus,
        EventName::DownloadsRunning,
        EventName::GameRunning,
        EventName::SignInStep,
        EventName::UpdateProgress,
        EventName::BackingUp,
        EventName::LaunchRequest,
        EventName::Membership,
    ];

    #[test]
    fn an_event_is_emitted_under_the_name_the_window_is_given() {
        for event in ALL {
            assert_eq!(serde_json::to_value(event).unwrap(), event.name());
        }
        let names: std::collections::HashSet<&str> = ALL.map(EventName::name).into();
        assert_eq!(names.len(), ALL.len());
    }
}
