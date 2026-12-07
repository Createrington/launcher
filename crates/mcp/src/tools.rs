use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// A tool as an AI client is told about it.
pub(crate) struct Tool {
    pub(crate) name: &'static str,
    pub(crate) title: &'static str,
    pub(crate) description: &'static str,
    pub(crate) changes_nothing: bool,
}

const INSTANCES_LIST: &str = "instances_list";

pub(crate) const TOOLS: [Tool; 1] = [Tool {
    name: INSTANCES_LIST,
    title: "List instances",
    description: "Lists the Minecraft instances the player has in the launcher. Each has an id, which the other tools take, and a name.",
    changes_nothing: true,
}];

impl Tool {
    pub(crate) fn named(name: &str) -> Option<&'static Tool> {
        TOOLS.iter().find(|tool| tool.name == name)
    }

    pub(crate) fn listed(&self) -> Value {
        json!({
            "name": self.name,
            "title": self.title,
            "description": self.description,
            "inputSchema": { "type": "object", "additionalProperties": false },
            "annotations": { "readOnlyHint": self.changes_nothing },
        })
    }
}

/// A tool call as the AI client made it, which is what the process on stdio hands the running launcher.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Call {
    pub name: String,
    #[serde(default)]
    pub arguments: Value,
}

/// A call the launcher knows how to answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Asked {
    Instances,
}

impl Asked {
    /// `None` for a tool this launcher does not have.
    pub(crate) fn of(call: &Call) -> Option<Self> {
        match call.name.as_str() {
            INSTANCES_LIST => Some(Self::Instances),
            _ => None,
        }
    }
}

/// What the running launcher says to a call.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Answer {
    Done(Value),
    /// Why the call has no result, in words for the model.
    Failed(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tool_told_to_a_client_is_one_the_launcher_answers() {
        for tool in &TOOLS {
            let call = Call {
                name: tool.name.to_owned(),
                arguments: Value::Null,
            };
            assert!(Asked::of(&call).is_some(), "{} has no answer", tool.name);
        }
    }

    #[test]
    fn a_tool_name_holds_only_what_the_protocol_allows() {
        for tool in &TOOLS {
            assert!((1..=128).contains(&tool.name.len()));
            assert!(tool
                .name
                .chars()
                .all(|letter| letter.is_ascii_alphanumeric() || "_-.".contains(letter)));
        }
    }
}
