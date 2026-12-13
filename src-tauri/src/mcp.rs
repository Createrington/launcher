use std::{
    io,
    path::{Path, PathBuf},
    time::Duration,
};

use launcher_core::{
    config,
    instance::{self, AskError, Question},
};
use launcher_install::Layout;
use launcher_mcp::{Answer, Call, Launcher};
use tauri::{AppHandle, Manager};

const ARGUMENT: &str = "--mcp";
const ANSWERED_WITHIN: Duration = Duration::from_secs(60);
const NOT_OPEN: &str =
    "The Createrington Launcher is not open. Ask the player to open it, then try again.";
const NOT_REACHED: &str = "The Createrington Launcher did not answer. Try again.";
const STARTING: &str = "The Createrington Launcher is still starting. Try again in a moment.";
const QUESTION_TOO_LONG: &str = "The call is longer than the Createrington Launcher reads.";
const ANSWER_TOO_LONG: &str =
    "The answer is too long to hand over. Ask for less at a time, for example one page or one kind.";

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
            None => failed(NOT_OPEN),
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

fn relayed(data: &Path, call: &Call) -> Answer {
    let Ok(question) = serde_json::to_string(call) else {
        return failed(NOT_REACHED);
    };
    match instance::ask(data, &question, ANSWERED_WITHIN) {
        Ok(answer) => serde_json::from_str(&answer).unwrap_or_else(|_| failed(NOT_REACHED)),
        Err(AskError::NotRunning) => failed(NOT_OPEN),
        Err(AskError::QuestionTooLong) => failed(QUESTION_TOO_LONG),
        Err(AskError::AnswerTooLong) => failed(ANSWER_TOO_LONG),
        Err(AskError::Refused | AskError::Io(_)) => failed(NOT_REACHED),
    }
}

fn failed(why: &str) -> Answer {
    Answer::Failed(why.to_owned())
}

/// Answers a call an AI client's process handed over.
pub(crate) fn answer(app: &AppHandle, question: Question) {
    // A question can come before the launcher has set up what answers it.
    let answer = match app.try_state::<Launcher>() {
        Some(launcher) => tauri::async_runtime::block_on(launcher.answer(question.text())),
        None => serde_json::to_string(&failed(STARTING)).unwrap_or_default(),
    };
    if let Err(error) = question.answer(answer) {
        log::warn!("an AI client could not be answered: {error}");
    }
}
