use std::sync::Arc;

use launcher_game::Settings;
use launcher_install::Instances;
use serde_json::json;

use crate::tools::{Answer, Asked, Call};

const TURNED_OFF: &str = "The player has not turned on AI clients in the Createrington Launcher. Ask them to turn it on under Settings, Integrations, then try again.";
const UNREADABLE: &str = "The launcher could not read the call.";

/// What of the running launcher the tools reach.
pub struct Launcher {
    settings: Arc<Settings>,
    instances: Instances,
}

impl Launcher {
    pub fn new(settings: Arc<Settings>, instances: Instances) -> Self {
        Self {
            settings,
            instances,
        }
    }

    /// Answers a call as the process on stdio handed it over, in the text that process hands back. Nothing is called while the player has AI clients turned off.
    pub async fn answer(&self, question: &str) -> String {
        let answer = match serde_json::from_str::<Call>(question) {
            Ok(call) => self.answer_to(&call).await,
            Err(_) => Answer::Failed(UNREADABLE.to_owned()),
        };
        serde_json::to_string(&answer).unwrap_or_default()
    }

    async fn answer_to(&self, call: &Call) -> Answer {
        if !self.settings.serves_ai_clients().await {
            log::info!(
                "an AI client called {} while AI clients are off, refused",
                call.name
            );
            return Answer::Failed(TURNED_OFF.to_owned());
        }
        let Some(asked) = Asked::of(call) else {
            log::warn!("an AI client called {}, which is no tool", call.name);
            return Answer::Failed(format!("This launcher has no tool named {}.", call.name));
        };
        log::info!("an AI client called {}", call.name);
        match asked {
            Asked::Instances => self.instances().await,
        }
    }

    async fn instances(&self) -> Answer {
        match self.instances.list().await {
            Ok(instances) => Answer::Done(
                instances
                    .iter()
                    .map(|instance| json!({ "id": instance.id, "name": instance.name }))
                    .collect(),
            ),
            Err(error) => Answer::Failed(error.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use launcher_core::config::Channel;
    use launcher_game::{LauncherChange, PreferencesChange};
    use launcher_testing::Scratch;
    use serde_json::Value;

    use super::*;

    const LIST: &str = r#"{"name":"instances_list","arguments":{}}"#;

    fn launcher(root: &Scratch) -> (Launcher, Arc<Settings>) {
        let settings = Arc::new(Settings::new(root.join("settings.json")));
        let instances = Instances::new(&**root, Channel::Dev);
        (Launcher::new(Arc::clone(&settings), instances), settings)
    }

    async fn turn_on(settings: &Settings) {
        let change = LauncherChange {
            preferences: PreferencesChange {
                ai_clients: Some(true),
                ..PreferencesChange::default()
            },
            ..LauncherChange::default()
        };
        settings.save_launcher_settings(change).await.unwrap();
    }

    async fn answered(launcher: &Launcher, question: &str) -> Answer {
        serde_json::from_str(&launcher.answer(question).await).unwrap()
    }

    #[tokio::test]
    async fn nothing_is_answered_until_the_player_turns_ai_clients_on() {
        let root = Scratch::new("mcp-off");
        let (launcher, settings) = launcher(&root);

        assert_eq!(
            answered(&launcher, LIST).await,
            Answer::Failed(TURNED_OFF.to_owned())
        );

        turn_on(&settings).await;
        assert!(matches!(
            answered(&launcher, LIST).await,
            Answer::Done(Value::Array(_))
        ));
    }

    #[tokio::test]
    async fn a_call_that_is_no_tool_or_cannot_be_read_says_so() {
        let root = Scratch::new("mcp-unknown");
        let (launcher, settings) = launcher(&root);
        turn_on(&settings).await;

        assert_eq!(
            answered(&launcher, r#"{"name":"settings_save"}"#).await,
            Answer::Failed("This launcher has no tool named settings_save.".to_owned())
        );
        assert_eq!(
            answered(&launcher, "not a call").await,
            Answer::Failed(UNREADABLE.to_owned())
        );
    }
}
