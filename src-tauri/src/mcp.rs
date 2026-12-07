use std::{io, path::PathBuf, time::Duration};

use launcher_core::{
    config,
    instance::{self, AskError, Question},
};
use launcher_install::{Instances, Layout};
use launcher_mcp::{Answer, Asked, Call};
use serde_json::json;
use tauri::{AppHandle, Manager};

const ARGUMENT: &str = "--mcp";
const ANSWERED_WITHIN: Duration = Duration::from_secs(60);
const NOT_OPEN: &str =
    "The Createrington Launcher is not open. Ask the player to open it, then try again.";
const NOT_REACHED: &str = "The Createrington Launcher did not answer. Try again.";

/// Whether this process was started by an AI client to serve it, in place of opening the launcher.
pub fn is_asked_for() -> bool {
    std::env::args_os()
        .nth(1)
        .is_some_and(|first| first == ARGUMENT)
}

/// Serves an AI client on stdin and stdout until it closes them. Opens no window and starts nothing of the launcher: each call is taken to the launcher that runs.
pub fn serve() {
    let data = data_folder();
    let served = launcher_mcp::serve(
        io::stdin().lock(),
        io::stdout().lock(),
        config::launcher_info().version,
        |call| match &data {
            Some(data) => relayed(data, call),
            None => Answer::Failed(NOT_OPEN.to_owned()),
        },
    );
    if let Err(error) = served {
        eprintln!("the AI client could not be served: {error}");
    }
}

// The folder Tauri names `app_local_data_dir`, found without an app: this process must look where the launcher keeps its port and token.
fn data_folder() -> Option<PathBuf> {
    let root = dirs::data_local_dir()?.join(config::channel().identifier());
    Some(Layout::new(root).data())
}

fn relayed(data: &std::path::Path, call: &Call) -> Answer {
    let Ok(question) = serde_json::to_string(call) else {
        return Answer::Failed(NOT_REACHED.to_owned());
    };
    match instance::ask(data, &question, ANSWERED_WITHIN) {
        Ok(answer) => {
            serde_json::from_str(&answer).unwrap_or_else(|_| Answer::Failed(NOT_REACHED.to_owned()))
        }
        Err(AskError::NotRunning) => Answer::Failed(NOT_OPEN.to_owned()),
        Err(AskError::Refused | AskError::Io(_)) => Answer::Failed(NOT_REACHED.to_owned()),
    }
}

/// Answers a call an AI client's process handed over.
pub(crate) fn answer(app: &AppHandle, question: Question) {
    let answer = match serde_json::from_str::<Call>(question.text()) {
        Ok(call) => {
            log::info!("an AI client called {}", call.name);
            tauri::async_runtime::block_on(answer_to(app, &call))
        }
        Err(_) => Answer::Failed("The call could not be read.".to_owned()),
    };
    let sent = serde_json::to_string(&answer)
        .map_err(io::Error::from)
        .and_then(|answer| question.answer(answer));
    if let Err(error) = sent {
        log::warn!("an AI client could not be answered: {error}");
    }
}

async fn answer_to(app: &AppHandle, call: &Call) -> Answer {
    match Asked::of(call) {
        Some(Asked::Instances) => match app.state::<Instances>().list().await {
            Ok(instances) => Answer::Done(
                instances
                    .iter()
                    .map(|instance| json!({ "id": instance.id, "name": instance.name }))
                    .collect(),
            ),
            Err(error) => Answer::Failed(error.to_string()),
        },
        None => Answer::Failed(format!("This launcher has no tool named {}.", call.name)),
    }
}
