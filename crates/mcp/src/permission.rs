use std::future::Future;

use launcher_game::{AiClientRules, Permission};
use serde::Serialize;

/// An area of the launcher the player rules on for AI clients: nothing, each time after asking, or without asking.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub enum ToolArea {
    /// The diagnostic report and the logs, which name the computer, the instances and the settings.
    Logs,
}

impl ToolArea {
    /// What the player's rules say about the area.
    pub(crate) const fn permission(self, rules: &AiClientRules) -> Permission {
        match self {
            Self::Logs => rules.logs,
        }
    }

    /// What the model is told about a tool of an area the player keeps off.
    pub(crate) const fn turned_off(self) -> &'static str {
        match self {
            Self::Logs => "The player has not allowed AI clients to read the logs and the diagnostic report of the Createrington Launcher. They can allow it under Settings, Integrations.",
        }
    }
}

/// What a tool needs from the player before it is answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Needs {
    /// It reads what is not personal: answered whenever AI clients are on.
    Nothing,
    /// The player's permission for the area.
    Permission(ToolArea),
}

/// What the player said to a question in the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Allowed,
    Declined,
    /// The question waited its time out, or was taken back.
    Unanswered,
}

/// The player, asked in the window whether an AI client may do something in an area.
pub trait Player: Sync {
    fn asked(&self, area: ToolArea) -> impl Future<Output = Verdict> + Send;
}
