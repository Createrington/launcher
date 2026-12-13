use launcher_api::{ContentKind, ContentLoader, ContentSort, ProjectSource};
use launcher_install::{InstanceId, LoaderKind};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// A tool call as the AI client made it, which is what the process on stdio hands the running launcher.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Call {
    pub name: String,
    #[serde(default)]
    pub arguments: Value,
}

/// What the running launcher says to a call.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Answer {
    Done(Value),
    /// Why the call has no result, in words for the model.
    Failed(String),
}

/// What the process on stdio asks the running launcher.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Question {
    Call(Call),
    /// Which tools the player's permissions keep from an AI client.
    Tools,
}

impl Question {
    pub(crate) fn written(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }
}

/// What the running launcher says to a question.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Said {
    /// The answer to a call. None to the question which tools are withheld.
    pub(crate) answer: Option<Answer>,
    /// The tools the player's permissions keep from an AI client at this moment, by name. None from a launcher that cannot tell yet.
    pub(crate) withheld: Option<Vec<String>>,
}

impl Said {
    /// As the running launcher hands it to the process on stdio.
    pub(crate) fn written(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }
}

/// A call the launcher knows how to answer, with the arguments it takes. A variant is named as its tool is.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "name", content = "arguments", rename_all = "snake_case")]
pub(crate) enum Asked {
    InstancesList(Nothing),
    InstanceContents(ContentsOf),
    ContentSearch(ContentSearch),
    ContentDetails(ContentProject),
    ContentVersions(ContentFiles),
    ContentUpdates(OfInstance),
    ModpackSearch(PackSearch),
    ModpackDetails(PackProject),
    ModpackVersions(PackFiles),
    MinecraftVersions(Nothing),
    LoaderVersions(LoaderOf),
    Diagnostics(Nothing),
    GameLog(LogOf),
    CrashReport(ReportOf),
    ContentChange(ContentChange),
    GameStart(OfInstance),
    GameStatus(StatusOf),
}

impl Asked {
    /// The call as the launcher answers it, or what is wrong with its name or its arguments, in words for the model.
    pub(crate) fn of(call: Call) -> Result<Self, String> {
        // A client may leave the arguments of a tool that takes none out.
        let arguments = match call.arguments {
            Value::Null => json!({}),
            given => given,
        };
        serde_json::from_value(json!({ "name": call.name, "arguments": arguments }))
            .map_err(|error| error.to_string())
    }
}

impl Asked {
    /// The instance the call is about, when it is about one.
    pub(crate) const fn instance(&self) -> Option<&InstanceId> {
        match self {
            Self::InstanceContents(ContentsOf { instance, .. })
            | Self::ContentSearch(ContentSearch { instance, .. })
            | Self::ContentDetails(ContentProject { instance, .. })
            | Self::ContentVersions(ContentFiles { instance, .. })
            | Self::ContentUpdates(OfInstance { instance })
            | Self::GameLog(LogOf { instance, .. })
            | Self::CrashReport(ReportOf { instance, .. })
            | Self::ContentChange(ContentChange { instance, .. })
            | Self::GameStart(OfInstance { instance })
            | Self::GameStatus(StatusOf { instance, .. }) => Some(instance),
            Self::InstancesList(_)
            | Self::ModpackSearch(_)
            | Self::ModpackDetails(_)
            | Self::ModpackVersions(_)
            | Self::MinecraftVersions(_)
            | Self::LoaderVersions(_)
            | Self::Diagnostics(_) => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Nothing {}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct OfInstance {
    pub(crate) instance: InstanceId,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct StatusOf {
    pub(crate) instance: InstanceId,
    #[serde(default)]
    pub(crate) wait_seconds: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ContentsOf {
    pub(crate) instance: InstanceId,
    #[serde(default)]
    pub(crate) kind: Option<Kind>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ContentSearch {
    pub(crate) instance: InstanceId,
    pub(crate) site: Site,
    pub(crate) kind: Kind,
    #[serde(default)]
    pub(crate) text: String,
    #[serde(default)]
    pub(crate) page: u32,
    #[serde(default)]
    pub(crate) sort: Option<ContentSort>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ContentProject {
    pub(crate) instance: InstanceId,
    pub(crate) site: Site,
    pub(crate) project_id: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ContentFiles {
    pub(crate) instance: InstanceId,
    pub(crate) site: Site,
    pub(crate) project_id: String,
    #[serde(default)]
    pub(crate) page: u32,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PackSearch {
    pub(crate) site: Site,
    #[serde(default)]
    pub(crate) text: String,
    #[serde(default)]
    pub(crate) page: u32,
    #[serde(default)]
    pub(crate) sort: Option<ContentSort>,
    #[serde(default)]
    pub(crate) loader: Option<LoaderKind>,
    #[serde(default)]
    pub(crate) minecraft_version: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PackProject {
    pub(crate) site: Site,
    pub(crate) project_id: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PackFiles {
    pub(crate) site: Site,
    pub(crate) project_id: String,
    #[serde(default)]
    pub(crate) page: u32,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct LoaderOf {
    pub(crate) loader: LoaderKind,
    pub(crate) minecraft_version: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct LogOf {
    pub(crate) instance: InstanceId,
    #[serde(default)]
    pub(crate) run: Option<Run>,
    #[serde(default)]
    pub(crate) lines: Option<u32>,
    #[serde(default)]
    pub(crate) from_line: Option<u32>,
    #[serde(default)]
    pub(crate) containing: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ReportOf {
    pub(crate) instance: InstanceId,
    #[serde(default)]
    pub(crate) name: Option<String>,
    #[serde(default)]
    pub(crate) lines: Option<u32>,
    #[serde(default)]
    pub(crate) from_line: Option<u32>,
    #[serde(default)]
    pub(crate) containing: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ContentChange {
    pub(crate) instance: InstanceId,
    #[serde(default)]
    pub(crate) add: Vec<Added>,
    #[serde(default)]
    pub(crate) update: Vec<String>,
    #[serde(default)]
    pub(crate) switch_off: Vec<String>,
    #[serde(default)]
    pub(crate) switch_on: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Added {
    pub(crate) site: Site,
    pub(crate) project_id: String,
    #[serde(default)]
    pub(crate) file_id: Option<String>,
}

/// A run of the game whose output the launcher keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Run {
    Last,
    Previous,
}

impl Run {
    pub(crate) const NAMES: &'static [&'static str] = &["last", "previous"];

    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Last => "last",
            Self::Previous => "previous",
        }
    }
}

/// The sites a tool asks. A closed list, where `ProjectSource` keeps any name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Site {
    Curseforge,
    Modrinth,
}

impl Site {
    pub(crate) const NAMES: &'static [&'static str] = &["curseforge", "modrinth"];

    pub(crate) const fn of(source: &ProjectSource) -> Option<Self> {
        match source {
            ProjectSource::Curseforge => Some(Self::Curseforge),
            ProjectSource::Modrinth => Some(Self::Modrinth),
            ProjectSource::Other(_) => None,
        }
    }
}

/// What an instance holds besides its game. A closed list, where `ContentKind` keeps any name and knows modpacks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Kind {
    Mod,
    Resourcepack,
    Shader,
}

impl Kind {
    pub(crate) const NAMES: &'static [&'static str] = &["mod", "resourcepack", "shader"];

    pub(crate) fn content(self) -> ContentKind {
        match self {
            Self::Mod => ContentKind::Mod,
            Self::Resourcepack => ContentKind::Resourcepack,
            Self::Shader => ContentKind::Shader,
        }
    }
}

pub(crate) const SORT_NAMES: &[&str] = &["relevance", "downloads", "newest", "updated"];
pub(crate) const LOADER_NAMES: &[&str] = &["neoforge", "forge", "fabric", "quilt"];

pub(crate) fn content_loader(loader: LoaderKind) -> ContentLoader {
    match loader {
        LoaderKind::NeoForge => ContentLoader::Neoforge,
        LoaderKind::Forge => ContentLoader::Forge,
        LoaderKind::Fabric => ContentLoader::Fabric,
        LoaderKind::Quilt => ContentLoader::Quilt,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(call: &str) -> Result<Asked, String> {
        Asked::of(serde_json::from_str(call).unwrap())
    }

    #[test]
    fn a_tool_without_arguments_is_called_with_none_with_null_and_with_an_empty_object() {
        for call in [
            r#"{"name":"instances_list"}"#,
            r#"{"name":"instances_list","arguments":null}"#,
            r#"{"name":"instances_list","arguments":{}}"#,
        ] {
            assert_eq!(asked(call), Ok(Asked::InstancesList(Nothing {})), "{call}");
        }
    }

    #[test]
    fn what_a_call_leaves_out_is_the_first_page_in_the_order_of_the_site() {
        let call = r#"{"name":"content_search","arguments":{"instance":"a","site":"modrinth","kind":"mod"}}"#;
        assert_eq!(
            asked(call),
            Ok(Asked::ContentSearch(ContentSearch {
                instance: "a".parse().unwrap(),
                site: Site::Modrinth,
                kind: Kind::Mod,
                text: String::new(),
                page: 0,
                sort: None,
            }))
        );
    }

    #[test]
    fn a_call_is_refused_in_words_that_say_what_is_wrong_with_it() {
        let missing = asked(r#"{"name":"content_updates","arguments":{}}"#).unwrap_err();
        assert!(missing.contains("missing field `instance`"), "{missing}");

        let unknown =
            asked(r#"{"name":"content_updates","arguments":{"instance":"a","force":true}}"#)
                .unwrap_err();
        assert!(unknown.contains("unknown field `force`"), "{unknown}");

        let elsewhere = asked(
            r#"{"name":"modpack_details","arguments":{"site":"planetminecraft","project_id":"1"}}"#,
        )
        .unwrap_err();
        assert!(elsewhere.contains("planetminecraft"), "{elsewhere}");

        let modpack = asked(
            r#"{"name":"content_search","arguments":{"instance":"a","site":"modrinth","kind":"modpack"}}"#,
        )
        .unwrap_err();
        assert!(modpack.contains("modpack"), "{modpack}");

        let nothing = asked(r#"{"name":"settings_save","arguments":{}}"#).unwrap_err();
        assert!(nothing.contains("settings_save"), "{nothing}");
    }

    #[test]
    fn the_names_a_tool_offers_are_the_ones_the_launcher_reads() {
        for name in Site::NAMES {
            serde_json::from_value::<Site>(json!(name)).unwrap();
        }
        for name in Kind::NAMES {
            let kind: Kind = serde_json::from_value(json!(name)).unwrap();
            assert_eq!(kind.content().name(), *name);
        }
        for name in SORT_NAMES {
            serde_json::from_value::<ContentSort>(json!(name)).unwrap();
        }
        for name in LOADER_NAMES {
            let loader: LoaderKind = serde_json::from_value(json!(name)).unwrap();
            assert_eq!(content_loader(loader).name(), *name);
        }
    }
}
