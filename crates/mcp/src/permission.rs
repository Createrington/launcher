use std::future::Future;

use launcher_game::{AiClientRules, Permission};

use crate::change::ChangeShown;
use serde::Serialize;

/// An area of the launcher the player rules on for AI clients: nothing, each time after asking, or without asking.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub enum ToolArea {
    /// The diagnostic report and the logs, which name the computer, the instances and the settings.
    Logs,
    /// What the instances hold: adding, updating and switching their content.
    Instances,
}

impl ToolArea {
    pub(crate) const fn permission(self, rules: &AiClientRules) -> Permission {
        match self {
            Self::Logs => rules.logs,
            Self::Instances => rules.instances,
        }
    }

    /// What the model is told about a tool of an area the player keeps off.
    pub(crate) const fn turned_off(self) -> &'static str {
        match self {
            Self::Logs => "The player has not allowed AI clients to read the logs and the diagnostic report of the Createrington Launcher. They can allow it under Settings, Integrations.",
            Self::Instances => "The player has not allowed AI clients to change the instances of the Createrington Launcher. They can allow it under Settings, Integrations.",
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
    /// The player's permission for the area, asked by the tool itself once it knows what the call would change, which the player is shown.
    PlanAllowed(ToolArea),
}

impl Needs {
    /// The area whose permission rules the tool, when one does.
    pub(crate) const fn area(self) -> Option<ToolArea> {
        match self {
            Self::Nothing => None,
            Self::Permission(area) | Self::PlanAllowed(area) => Some(area),
        }
    }
}

/// A question for the player: whether an AI client may do something in an area, and for a change what it would do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asking {
    pub area: ToolArea,
    pub change: Option<ChangeShown>,
}

impl Asking {
    pub(crate) const fn about(area: ToolArea) -> Self {
        Self { area, change: None }
    }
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
    fn asked(&self, asking: Asking) -> impl Future<Output = Verdict> + Send;
}
