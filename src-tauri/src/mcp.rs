use std::{io, path::PathBuf, sync::Arc};

use launcher_auth::Auth;
use launcher_content::{CurseforgeKey, Modrinth, Searches};
use launcher_core::{config, instance::Question};
use launcher_game::{Game, Mask, Settings};
use launcher_install::{Installers, Instances, Layout};
use launcher_mcp::{Launcher, ARGUMENT};
use tauri::{AppHandle, Manager};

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
        |call| launcher_mcp::relayed(data.as_deref(), call),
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

/// Answers a call an AI client's process handed over.
pub(crate) fn answer(app: &AppHandle, question: Question) {
    let answer = tauri::async_runtime::block_on(answered(app, question.text()))
        .unwrap_or_else(launcher_mcp::answer_while_starting);
    if let Err(error) = question.answer(answer) {
        log::warn!("an AI client could not be answered: {error}");
    }
}

// `None` for a question that comes before the launcher has set up what answers it.
async fn answered(app: &AppHandle, question: &str) -> Option<String> {
    let settings = app.try_state::<Arc<Settings>>()?;
    let instances = app.try_state::<Instances>()?;
    let installers = app.try_state::<Installers>()?;
    let game = app.try_state::<Game>()?;
    let mask = app.try_state::<Mask>()?;
    let auth = app.try_state::<Auth>()?;
    let modrinth = app.try_state::<Arc<Modrinth>>()?;
    let curseforge_key = app.try_state::<Arc<CurseforgeKey>>()?;
    let searches = app.try_state::<Searches>()?;
    let launcher = Launcher {
        settings: settings.inner(),
        instances: instances.inner(),
        installers: installers.inner(),
        game: game.inner(),
        mask: mask.inner(),
        app: auth.inner(),
        modrinth: modrinth.inner(),
        curseforge_key: curseforge_key.inner(),
        searches: searches.inner(),
    };
    Some(launcher.answer(question).await)
}

/// The entry an AI client's configuration takes to start this launcher as its tool provider.
pub(crate) fn configuration() -> io::Result<String> {
    Ok(launcher_mcp::configuration_of(&program()?))
}

fn program() -> io::Result<PathBuf> {
    // Inside an AppImage the running program lies in a mount that is gone once the launcher closes: the file to start is the AppImage.
    #[cfg(target_os = "linux")]
    if let Some(image) = std::env::var_os("APPIMAGE") {
        return Ok(PathBuf::from(image));
    }
    std::env::current_exe()
}
