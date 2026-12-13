use std::path::Path;

use serde::Serialize;

/// The argument that makes the launcher's program serve an AI client in place of opening the launcher.
pub const ARGUMENT: &str = "--mcp";

#[derive(Serialize)]
struct Start<'a> {
    command: &'a str,
    args: [&'a str; 1],
}

/// How an AI client starts `program` as its tool provider, as the entry a client's configuration takes: the program and its arguments apart, in JSON.
pub fn configuration_of(program: &Path) -> String {
    let start = Start {
        command: &program.to_string_lossy(),
        args: [ARGUMENT],
    };
    serde_json::to_string(&start).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use serde_json::{json, Value};

    use super::*;

    #[test]
    fn the_program_and_its_argument_are_two_values_a_client_reads_back_whole() {
        let program = r"C:\Program Files\Createrington Launcher\createrington-launcher.exe";
        let written = configuration_of(Path::new(program));

        assert_eq!(
            written,
            r#"{"command":"C:\\Program Files\\Createrington Launcher\\createrington-launcher.exe","args":["--mcp"]}"#
        );
        assert_eq!(
            serde_json::from_str::<Value>(&written).unwrap(),
            json!({ "command": program, "args": ["--mcp"] })
        );
    }
}
