use std::time::Duration;

use serde_json::{json, Map, Value};

use crate::{
    asked::{Kind, Run, Site, LOADER_NAMES, SORT_NAMES},
    change::CHANGED_WITHIN,
    permission::{Needs, ToolArea},
    start::{MOST_WAITED, STARTS_WITHIN},
};

/// A tool as an AI client is told about it.
pub(crate) struct Tool {
    pub(crate) name: &'static str,
    pub(crate) title: &'static str,
    pub(crate) description: &'static str,
    pub(crate) arguments: &'static [Argument],
    pub(crate) changes_nothing: bool,
    pub(crate) needs: Needs,
    /// How long a call may wait for something besides the player: a download, a game.
    pub(crate) waits: Duration,
}

/// One argument of a tool. What it is called and what it holds is what the tool's variant of `Asked` reads.
pub(crate) struct Argument {
    pub(crate) name: &'static str,
    pub(crate) description: &'static str,
    pub(crate) holds: Holds,
    pub(crate) needed: bool,
}

pub(crate) enum Holds {
    Text,
    Count,
    OneOf(&'static [&'static str]),
    Texts,
    /// A list of objects, each with these arguments.
    Each(&'static [Argument]),
}

const fn needed(argument: Argument) -> Argument {
    Argument {
        needed: true,
        ..argument
    }
}

const INSTANCE: Argument = Argument {
    name: "instance",
    description: "The id of an instance, as instances_list gives it.",
    holds: Holds::Text,
    needed: true,
};
const SITE: Argument = Argument {
    name: "site",
    description: "The site to ask.",
    holds: Holds::OneOf(Site::NAMES),
    needed: true,
};
const KIND: Argument = Argument {
    name: "kind",
    description: "What to search for.",
    holds: Holds::OneOf(Kind::NAMES),
    needed: true,
};
const ONLY_KIND: Argument = Argument {
    name: "kind",
    description: "Lists this kind only. Leave it out for everything.",
    holds: Holds::OneOf(Kind::NAMES),
    needed: false,
};
const TEXT: Argument = Argument {
    name: "text",
    description: "The words to search for. Leave it out to browse.",
    holds: Holds::Text,
    needed: false,
};
const PAGE: Argument = Argument {
    name: "page",
    description: "The page of the list, counted from 0. Leave it out for the first page.",
    holds: Holds::Count,
    needed: false,
};
const SORT: Argument = Argument {
    name: "sort",
    description: "The order of the results, the most first. Leave it out for the site's own order.",
    holds: Holds::OneOf(SORT_NAMES),
    needed: false,
};
const PROJECT: Argument = Argument {
    name: "project_id",
    description: "The id of a project on the site, as a search gives it.",
    holds: Holds::Text,
    needed: true,
};
const LOADER: Argument = Argument {
    name: "loader",
    description: "A mod loader.",
    holds: Holds::OneOf(LOADER_NAMES),
    needed: false,
};
const MINECRAFT_VERSION: Argument = Argument {
    name: "minecraft_version",
    description: "A Minecraft version, like 1.21.1.",
    holds: Holds::Text,
    needed: false,
};
const RUN: Argument = Argument {
    name: "run",
    description:
        "Which run of the game: the last one, or the one before it. Leave it out for the last.",
    holds: Holds::OneOf(Run::NAMES),
    needed: false,
};
const REPORT: Argument = Argument {
    name: "name",
    description: "The file name of a crash report, as game_log and crash_report list them. Leave it out for the newest.",
    holds: Holds::Text,
    needed: false,
};
const LINES: Argument = Argument {
    name: "lines",
    description: "Reads this many lines, up to 1000: the last ones of a log, the first ones of a crash report, unless from_line says where to begin.",
    holds: Holds::Count,
    needed: false,
};
const FROM_LINE: Argument = Argument {
    name: "from_line",
    description:
        "Reads the lines from this one on, counted from 1: 200 of them unless lines says how many.",
    holds: Holds::Count,
    needed: false,
};
const CONTAINING: Argument = Argument {
    name: "containing",
    description: "Reads only the lines that hold this text, whichever case its letters are in. Each is told after its line number, so the lines around it can be read with from_line.",
    holds: Holds::Text,
    needed: false,
};

const FILE: Argument = Argument {
    name: "file_id",
    description: "A file of the project, as content_versions gives it. Leave it out for the newest file that fits the instance.",
    holds: Holds::Text,
    needed: false,
};
const ADD: Argument = Argument {
    name: "add",
    description: "Projects to add to the instance. A project the instance holds already is updated to the file instead.",
    holds: Holds::Each(&[SITE, PROJECT, FILE]),
    needed: false,
};
const UPDATE: Argument = Argument {
    name: "update",
    description:
        "Installed files to update to their newest file, by path, as content_updates gives them.",
    holds: Holds::Texts,
    needed: false,
};
const SWITCH_OFF: Argument = Argument {
    name: "switch_off",
    description: "Installed files to switch off, by path, as instance_contents gives them. A file that is switched off stays in its folder and the game does not load it.",
    holds: Holds::Texts,
    needed: false,
};
const SWITCH_ON: Argument = Argument {
    name: "switch_on",
    description: "Switched off files to switch on again, by path, as instance_contents gives them.",
    holds: Holds::Texts,
    needed: false,
};
const WAIT: Argument = Argument {
    name: "wait_seconds",
    description: "Waits up to this many seconds, 300 at most, for a game that runs to end before answering. Leave it out to answer at once.",
    holds: Holds::Count,
    needed: false,
};

pub(crate) const TOOLS: [Tool; 17] = [
    Tool {
        name: "instances_list",
        title: "List instances",
        description: "Lists the Minecraft instances the player has in the launcher. Each has an id, which the other tools take, a name, the folder on this computer it lies in (the game's own folder, with mods, config, saves and logs in it), the Minecraft version and mod loader it runs, the modpack it was made from, and whether its game is running.",
        arguments: &[],
        changes_nothing: true,
        needs: Needs::Nothing,
        waits: Duration::ZERO,
    },
    Tool {
        name: "instance_contents",
        title: "List the content of an instance",
        description: "Lists the mods, resource packs and shaders an instance holds. Each has its path in the instance, a name, a version, whether it is switched on, where it came from (the modpack, added by the player through the launcher, or put into the folder by hand) and, when known, its project on CurseForge or Modrinth.",
        arguments: &[INSTANCE, ONLY_KIND],
        changes_nothing: true,
        needs: Needs::Nothing,
        waits: Duration::ZERO,
    },
    Tool {
        name: "content_search",
        title: "Search mods, resource packs and shaders",
        description: "Searches CurseForge or Modrinth for mods, resource packs or shaders that run on the Minecraft version and mod loader of an instance. Answers one page of 20 projects, each with its id on the site and, when the instance already holds the project, the path of its file.",
        arguments: &[INSTANCE, SITE, KIND, TEXT, PAGE, SORT],
        changes_nothing: true,
        needs: Needs::Nothing,
        waits: Duration::ZERO,
    },
    Tool {
        name: "content_details",
        title: "Describe a mod, resource pack or shader",
        description: "Tells what a site says about one mod, resource pack or shader: its description, categories, license, links and how often it was downloaded. The description is the author's own text and may be long.",
        arguments: &[INSTANCE, SITE, PROJECT],
        changes_nothing: true,
        needs: Needs::Nothing,
        waits: Duration::ZERO,
    },
    Tool {
        name: "content_versions",
        title: "List the files of a mod, resource pack or shader",
        description: "Lists the files of a project that run on the Minecraft version and mod loader of an instance, newest first, 20 a page. Each names the projects it needs. Also names the file the instance holds and the newest file that fits.",
        arguments: &[INSTANCE, SITE, PROJECT, PAGE],
        changes_nothing: true,
        needs: Needs::Nothing,
        waits: Duration::ZERO,
    },
    Tool {
        name: "content_updates",
        title: "List the updates for an instance",
        description: "Lists the content of an instance that its site has a newer file for, by the path of the file in the instance.",
        arguments: &[INSTANCE],
        changes_nothing: true,
        needs: Needs::Nothing,
        waits: Duration::ZERO,
    },
    Tool {
        name: "modpack_search",
        title: "Search modpacks",
        description: "Searches CurseForge or Modrinth for modpacks this launcher can install. Answers one page of 20 modpacks, each with its id on the site and, when the player already has it, the id of its instance.",
        arguments: &[SITE, TEXT, PAGE, SORT, LOADER, MINECRAFT_VERSION],
        changes_nothing: true,
        needs: Needs::Nothing,
        waits: Duration::ZERO,
    },
    Tool {
        name: "modpack_details",
        title: "Describe a modpack",
        description: "Tells what a site says about one modpack: its description, categories, license, links and how often it was downloaded. The description is the author's own text and may be long.",
        arguments: &[SITE, PROJECT],
        changes_nothing: true,
        needs: Needs::Nothing,
        waits: Duration::ZERO,
    },
    Tool {
        name: "modpack_versions",
        title: "List the versions of a modpack",
        description: "Lists the versions of a modpack, newest first, 20 a page, each with its Minecraft version, its mod loader and whether this launcher can install it.",
        arguments: &[SITE, PROJECT, PAGE],
        changes_nothing: true,
        needs: Needs::Nothing,
        waits: Duration::ZERO,
    },
    Tool {
        name: "minecraft_versions",
        title: "List Minecraft versions",
        description: "Lists the Minecraft versions the launcher can make an instance for, newest first.",
        arguments: &[],
        changes_nothing: true,
        needs: Needs::Nothing,
        waits: Duration::ZERO,
    },
    Tool {
        name: "loader_versions",
        title: "List the versions of a mod loader",
        description: "Lists the versions of a mod loader an instance for a Minecraft version can be made with, the stable ones first and the newest first among them.",
        arguments: &[needed(LOADER), needed(MINECRAFT_VERSION)],
        changes_nothing: true,
        needs: Needs::Nothing,
        waits: Duration::ZERO,
    },
    Tool {
        name: "diagnostics",
        title: "Read the diagnostic report",
        description: "The launcher's diagnostic report as text, for troubleshooting: the computer, every instance, the settings, and the last lines of the launcher's log and of the log of the game that ran last. Access tokens and the name of the computer's user are masked; the player's Minecraft name is not. The player may be asked in the launcher's window before it is handed over, which can take a while.",
        arguments: &[],
        changes_nothing: true,
        needs: Needs::Permission(ToolArea::Logs),
        waits: Duration::ZERO,
    },
    Tool {
        name: "game_log",
        title: "Read the game log of an instance",
        description: "Where the launcher keeps what the game of an instance printed in its last run, or in the run before it: for finding out why a game crashed, why a mod did not load or what went wrong in the game. Answers the path of that file, its size and how long ago it was last written, whether the game still runs and how the last start went (as game_status tells it), the folder of the game's own logs (latest.log, debug.log) and the crash reports the game left in the instance, newest first. If you can read files on this computer, read the file yourself. If you cannot, ask for lines: with lines, from_line or containing the answer also holds lines of the file, 40,000 letters at most, with how many lines the file has and which of them the answer holds; in those lines access tokens and the name of the computer's user are masked. The player may be asked in the launcher's window before it is handed over, which can take a while.",
        arguments: &[INSTANCE, RUN, LINES, FROM_LINE, CONTAINING],
        changes_nothing: true,
        needs: Needs::Permission(ToolArea::Logs),
        waits: Duration::ZERO,
    },
    Tool {
        name: "crash_report",
        title: "Read a crash report of an instance",
        description: "Where a crash report the game left in an instance lies: the newest, or the one named. Minecraft writes one when it crashes (often two within seconds, the earlier names the cause), Java writes one (hs_err_pid) when it crashes itself. Answers the path of the file, its size and how long ago it was written, and the other reports of the instance, newest first. What failed and where is at the start of a report, the long list of mods at its end. If you can read files on this computer, read the file yourself. If you cannot, ask for lines: with lines, from_line or containing the answer also holds lines of the report, 40,000 letters at most, with how many lines it has and which of them the answer holds; in those lines access tokens and the name of the computer's user are masked. The player may be asked in the launcher's window before it is handed over, which can take a while.",
        arguments: &[INSTANCE, REPORT, LINES, FROM_LINE, CONTAINING],
        changes_nothing: true,
        needs: Needs::Permission(ToolArea::Logs),
        waits: Duration::ZERO,
    },
    Tool {
        name: "content_change",
        title: "Change the content of an instance",
        description: "Adds, updates and switches mods, resource packs and shaders of one instance, 50 changes a call at most, all of them as one plan. The launcher works out what the plan installs: each file, and the files it requires. Unless the player allowed changes without asking, the plan is shown in the launcher's window and nothing changes until the player allows it there, which can take minutes: say what you are about to change and why before you call. Refused while the game of the instance runs and for an instance whose content the player does not manage. A file its author lets no launcher download is not installed: the answer names it with its page, for the player to download. The answer lists what was installed, switched and left out, and what failed with the reason. Paths change when a file is updated or switched: read them again with instance_contents. It deletes nothing: to take content out, switch it off.",
        arguments: &[INSTANCE, ADD, UPDATE, SWITCH_OFF, SWITCH_ON],
        changes_nothing: false,
        needs: Needs::PlanAllowed(ToolArea::Instances),
        waits: CHANGED_WITHIN,
    },
    Tool {
        name: "game_start",
        title: "Start the game of an instance",
        description: "Starts the game of an instance on the player's screen, as their click on Play does: the launcher checks the instance first, brings what it lacks and then starts Minecraft. The player is asked in the launcher's window before every start, whatever they allowed, which can take minutes: say why you want to start the game before you call. One game runs at a time. Answers once the game's process runs, or with why it was not started, in the shape game_status answers in. A modded game then loads for a minute or more, and a mod that breaks it ends it during that time: follow it with game_status, and read what it printed with game_log. The game stays open until the player closes it: nothing here stops it, and the content of the instance cannot be changed while it runs.",
        arguments: &[INSTANCE],
        changes_nothing: false,
        needs: Needs::AlwaysAsked(ToolArea::Instances),
        waits: STARTS_WITHIN,
    },
    Tool {
        name: "game_status",
        title: "Follow the game of an instance",
        description: "Whether the game of an instance runs, and how its last start since the launcher was opened went: starting, running, closed by the player, stopped through the launcher, crashed (with the exit code and the cause, when the launcher knows it) or not started (with why). With wait_seconds the answer comes when the game no longer runs or when the time is up, whichever is first: after game_start, wait a minute or two to learn whether the game crashes while it loads. A game that still runs after that has most likely loaded. What the game printed is behind game_log, a crash report behind crash_report.",
        arguments: &[INSTANCE, WAIT],
        changes_nothing: true,
        needs: Needs::Nothing,
        waits: Duration::from_secs(MOST_WAITED),
    },
];

impl Tool {
    pub(crate) fn named(name: &str) -> Option<&'static Tool> {
        TOOLS.iter().find(|tool| tool.name == name)
    }

    /// Whether the tool is among the ones `withheld` names, which the player's permissions keep from an AI client.
    pub(crate) fn is_among(&self, withheld: &[String]) -> bool {
        withheld.iter().any(|name| name == self.name)
    }

    pub(crate) fn listed(&self) -> Value {
        json!({
            "name": self.name,
            "title": self.title,
            "description": self.description,
            "inputSchema": object_of(self.arguments),
            "annotations": { "readOnlyHint": self.changes_nothing },
        })
    }
}

fn object_of(arguments: &[Argument]) -> Value {
    let properties: Map<String, Value> = arguments
        .iter()
        .map(|argument| (argument.name.to_owned(), argument.listed()))
        .collect();
    let required: Vec<&str> = arguments
        .iter()
        .filter(|argument| argument.needed)
        .map(|argument| argument.name)
        .collect();
    json!({
        "type": "object",
        "properties": properties,
        "required": required,
        "additionalProperties": false,
    })
}

impl Argument {
    fn listed(&self) -> Value {
        match self.holds {
            Holds::Texts => json!({
                "type": "array",
                "items": { "type": "string" },
                "description": self.description,
            }),
            Holds::Each(arguments) => json!({
                "type": "array",
                "items": object_of(arguments),
                "description": self.description,
            }),
            Holds::Text => json!({ "type": "string", "description": self.description }),
            Holds::Count => {
                json!({ "type": "integer", "minimum": 0, "description": self.description })
            }
            Holds::OneOf(names) => {
                json!({ "type": "string", "enum": names, "description": self.description })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use launcher_api::CONTENT_PAGE_SIZE;
    use launcher_game::LINES_MOST_LETTERS;

    use super::*;
    use crate::{
        asked::{Asked, Call},
        launcher::{LINES_UNASKED, MOST_LINES},
    };

    fn sample(argument: &Argument) -> Value {
        match argument.holds {
            Holds::Text => json!("1.21.1"),
            Holds::Count => json!(2),
            Holds::OneOf(names) => json!(names[names.len() - 1]),
            Holds::Texts => json!(["mods/a.jar"]),
            Holds::Each(arguments) => {
                let each: Map<String, Value> = arguments
                    .iter()
                    .map(|argument| (argument.name.to_owned(), sample(argument)))
                    .collect();
                json!([each])
            }
        }
    }

    fn asked(tool: &Tool, arguments: Map<String, Value>) -> Result<Asked, String> {
        Asked::of(Call {
            name: tool.name.to_owned(),
            arguments: Value::Object(arguments),
        })
    }

    fn given(tool: &Tool, only_needed: bool) -> Map<String, Value> {
        tool.arguments
            .iter()
            .filter(|argument| argument.needed || !only_needed)
            .map(|argument| (argument.name.to_owned(), sample(argument)))
            .collect()
    }

    #[test]
    fn every_tool_is_answered_with_all_its_arguments_and_with_only_the_needed_ones() {
        for tool in &TOOLS {
            for only_needed in [false, true] {
                let read = asked(tool, given(tool, only_needed));
                assert!(read.is_ok(), "{}: {read:?}", tool.name);
            }
        }
    }

    #[test]
    fn every_tool_refuses_a_call_without_a_needed_argument_and_one_with_an_argument_it_does_not_name(
    ) {
        for tool in &TOOLS {
            for argument in tool.arguments.iter().filter(|argument| argument.needed) {
                let mut arguments = given(tool, false);
                arguments.remove(argument.name);
                assert!(
                    asked(tool, arguments).is_err(),
                    "{} is answered without {}",
                    tool.name,
                    argument.name
                );
            }
            let mut arguments = given(tool, false);
            arguments.insert("unnamed".to_owned(), json!(true));
            assert!(
                asked(tool, arguments).is_err(),
                "{} takes an argument it does not name",
                tool.name
            );
        }
    }

    #[test]
    fn every_argument_refuses_a_value_of_another_shape() {
        for tool in &TOOLS {
            for argument in tool.arguments {
                let wrong = match argument.holds {
                    Holds::Text | Holds::OneOf(_) | Holds::Texts | Holds::Each(_) => json!(7),
                    Holds::Count => json!("first"),
                };
                let mut arguments = given(tool, false);
                arguments.insert(argument.name.to_owned(), wrong);
                assert!(
                    asked(tool, arguments).is_err(),
                    "{} takes any {}",
                    tool.name,
                    argument.name
                );
            }
        }
    }

    #[test]
    fn a_tool_is_listed_with_the_arguments_a_call_must_and_may_give() {
        let listed = Tool::named("content_search").unwrap().listed();
        let schema = &listed["inputSchema"];

        assert_eq!(schema["type"], "object");
        assert_eq!(schema["required"], json!(["instance", "site", "kind"]));
        assert_eq!(
            schema["properties"]["site"]["enum"],
            json!(["curseforge", "modrinth"])
        );
        assert_eq!(schema["properties"]["page"]["type"], "integer");
        assert_eq!(schema["additionalProperties"], false);
        assert_eq!(listed["annotations"]["readOnlyHint"], true);

        let bare = Tool::named("instances_list").unwrap().listed();
        assert_eq!(bare["inputSchema"]["properties"], json!({}));
        assert_eq!(bare["inputSchema"]["required"], json!([]));
    }

    #[test]
    fn a_number_a_description_names_is_the_one_the_launcher_keeps_to() {
        let described = |tool: &str| Tool::named(tool).unwrap().description;

        let letters = format!("{LINES_MOST_LETTERS} letters at most");
        for tool in ["game_log", "crash_report"] {
            let ungrouped = described(tool).replace(',', "");
            assert!(ungrouped.contains(&letters), "{tool}");
        }
        assert!(LINES.description.contains(&format!("up to {MOST_LINES}")));
        assert!(FROM_LINE
            .description
            .contains(&format!("{LINES_UNASKED} of them")));

        let changes = format!("{} changes a call at most", crate::change::MOST_CHANGES);
        assert!(described("content_change").contains(&changes));
        assert!(WAIT.description.contains(&format!("{MOST_WAITED} at most")));

        let paged = [
            "content_search",
            "content_versions",
            "modpack_search",
            "modpack_versions",
        ];
        for tool in paged {
            let page = [
                format!("one page of {CONTENT_PAGE_SIZE} "),
                format!(", {CONTENT_PAGE_SIZE} a page"),
            ];
            assert!(
                page.iter().any(|said| described(tool).contains(said)),
                "{tool}"
            );
        }
    }

    #[test]
    fn a_tool_name_is_told_once_and_holds_only_what_the_protocol_allows() {
        for (at, tool) in TOOLS.iter().enumerate() {
            assert!((1..=128).contains(&tool.name.len()));
            assert!(tool
                .name
                .chars()
                .all(|letter| letter.is_ascii_alphanumeric() || "_-.".contains(letter)));
            assert!(TOOLS[..at].iter().all(|before| before.name != tool.name));
        }
    }
}
