use std::io::{self, BufRead, Write};

use serde::Deserialize;
use serde_json::{json, Value};

use crate::{
    asked::{Answer, Call},
    tools::{Tool, TOOLS},
};

const VERSIONS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
const SERVER_NAME: &str = "createrington-launcher";
const INSTRUCTIONS: &str = "Tools of the Createrington Launcher, a Minecraft launcher on the player's computer. They answer only while the launcher is open.";

const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;

#[derive(Deserialize)]
struct Message {
    id: Option<Value>,
    method: Option<String>,
    #[serde(default)]
    params: Value,
}

/// Answers the requests of an AI client, one JSON message a line, until `input` ends. `ask` takes a call to the running launcher. Nothing but answers is written to `output`.
pub fn serve(
    input: impl BufRead,
    mut output: impl Write,
    version: &str,
    ask: impl Fn(&Call) -> Answer,
) -> io::Result<()> {
    for line in input.lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        if let Some(answer) = answer_to(&line, version, &ask) {
            // One write for the message and its newline: a line torn by another writer is no message.
            let mut message = serde_json::to_vec(&answer)?;
            message.push(b'\n');
            output.write_all(&message)?;
            output.flush()?;
        }
    }
    Ok(())
}

fn answer_to(line: &str, version: &str, ask: &impl Fn(&Call) -> Answer) -> Option<Value> {
    let Ok(message) = serde_json::from_str::<Message>(line) else {
        return Some(failure(Value::Null, PARSE_ERROR, "Parse error"));
    };
    let method = message.method?;
    // A message without an id is a notification and never gets an answer.
    let id = message.id?;
    if !id.is_string() && !id.is_number() {
        return Some(failure(Value::Null, INVALID_REQUEST, "Invalid request"));
    }
    Some(match method.as_str() {
        "initialize" => result(id, initialized(&message.params, version)),
        "ping" => result(id, json!({})),
        "tools/list" => result(
            id,
            json!({ "tools": TOOLS.iter().map(Tool::listed).collect::<Vec<_>>() }),
        ),
        "tools/call" => match called(message.params) {
            Ok(call) => result(id, tool_result(ask(&call))),
            Err(why) => failure(id, INVALID_PARAMS, &why),
        },
        _ => failure(id, METHOD_NOT_FOUND, "Method not found"),
    })
}

fn initialized(params: &Value, version: &str) -> Value {
    let asked = params.get("protocolVersion").and_then(Value::as_str);
    let spoken = asked
        .and_then(|asked| VERSIONS.iter().find(|known| **known == asked))
        .unwrap_or(&VERSIONS[0]);
    json!({
        "protocolVersion": spoken,
        "capabilities": { "tools": {} },
        "serverInfo": { "name": SERVER_NAME, "version": version },
        "instructions": INSTRUCTIONS,
    })
}

fn called(params: Value) -> Result<Call, String> {
    let call: Call = serde_json::from_value(params).map_err(|_| "Invalid tool call".to_owned())?;
    if Tool::named(&call.name).is_none() {
        return Err(format!("Unknown tool: {}", call.name));
    }
    Ok(call)
}

fn tool_result(answer: Answer) -> Value {
    let (text, failed) = match answer {
        Answer::Done(Value::String(text)) => (text, false),
        Answer::Done(told) => (told.to_string(), false),
        Answer::Failed(why) => (why, true),
    };
    json!({ "content": [{ "type": "text", "text": text }], "isError": failed })
}

fn result(id: Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn failure(id: Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn served(input: &str, ask: impl Fn(&Call) -> Answer) -> Vec<Value> {
        let mut output = Vec::new();
        serve(input.as_bytes(), &mut output, "1.2.3", ask).unwrap();
        String::from_utf8(output)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    fn unasked(_: &Call) -> Answer {
        panic!("the launcher was asked")
    }

    #[test]
    fn a_client_is_greeted_in_the_version_it_speaks_and_told_the_tools() {
        let answers = served(
            concat!(
                r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"client","version":"1"}}}"#,
                "\n",
                r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
                "\n\n",
                r#"{"jsonrpc":"2.0","id":"two","method":"tools/list"}"#,
                "\n",
                r#"{"jsonrpc":"2.0","id":3,"method":"ping"}"#,
                "\n",
            ),
            unasked,
        );

        assert_eq!(answers.len(), 3);
        assert_eq!(answers[0]["id"], 1);
        assert_eq!(answers[0]["result"]["protocolVersion"], "2025-06-18");
        assert_eq!(answers[0]["result"]["serverInfo"]["version"], "1.2.3");
        assert_eq!(answers[0]["result"]["capabilities"], json!({ "tools": {} }));
        assert_eq!(answers[1]["id"], "two");
        let tools = answers[1]["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.len(), TOOLS.len());
        assert_eq!(tools[0]["name"], "instances_list");
        assert_eq!(tools[0]["inputSchema"]["type"], "object");
        assert_eq!(
            answers[2],
            json!({ "jsonrpc": "2.0", "id": 3, "result": {} })
        );
    }

    #[test]
    fn a_client_of_a_version_the_launcher_does_not_speak_is_told_its_newest() {
        let answers = served(
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"1999-01-01"}}"#,
            unasked,
        );
        assert_eq!(answers[0]["result"]["protocolVersion"], VERSIONS[0]);
    }

    #[test]
    fn a_call_is_taken_to_the_launcher_and_its_answer_is_the_text() {
        let answers = served(
            r#"{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"instances_list","arguments":{}}}"#,
            |call| {
                assert_eq!(call.name, "instances_list");
                Answer::Done(json!([{ "id": "a", "name": "Créé" }]))
            },
        );

        let result = &answers[0]["result"];
        assert_eq!(result["isError"], false);
        assert_eq!(result["content"][0]["type"], "text");
        let text = result["content"][0]["text"].as_str().unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(text).unwrap(),
            json!([{ "id": "a", "name": "Créé" }])
        );
    }

    #[test]
    fn an_answer_that_is_a_text_is_handed_on_as_it_is() {
        let answers = served(
            r#"{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"diagnostics"}}"#,
            |_| Answer::Done(json!("Launcher 1.2.3\nWindows 11")),
        );
        assert_eq!(
            answers[0]["result"]["content"][0]["text"],
            "Launcher 1.2.3\nWindows 11"
        );
    }

    #[test]
    fn a_call_the_launcher_fails_is_a_result_that_says_why() {
        let answers = served(
            r#"{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"instances_list"}}"#,
            |_| Answer::Failed("The launcher is not open.".to_owned()),
        );

        let result = &answers[0]["result"];
        assert_eq!(result["isError"], true);
        assert_eq!(result["content"][0]["text"], "The launcher is not open.");
    }

    #[test]
    fn an_unknown_tool_never_reaches_the_launcher() {
        let answers = served(
            r#"{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"settings_save","arguments":{}}}"#,
            unasked,
        );
        assert_eq!(answers[0]["error"]["code"], INVALID_PARAMS);
        assert_eq!(
            answers[0]["error"]["message"],
            "Unknown tool: settings_save"
        );
    }

    #[test]
    fn what_is_no_request_is_refused_or_passed_over_and_the_next_line_is_still_answered() {
        let answers = served(
            concat!(
                "not json\n",
                r#"{"jsonrpc":"2.0","id":4,"method":"server/discover"}"#,
                "\n",
                r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":4}}"#,
                "\n",
                r#"{"jsonrpc":"2.0","id":9,"result":{}}"#,
                "\n",
                r#"{"jsonrpc":"2.0","id":5,"method":"ping"}"#,
                "\n",
            ),
            unasked,
        );

        assert_eq!(answers.len(), 3);
        assert_eq!(answers[0]["error"]["code"], PARSE_ERROR);
        assert_eq!(answers[0]["id"], Value::Null);
        assert_eq!(answers[1]["error"]["code"], METHOD_NOT_FOUND);
        assert_eq!(answers[2]["id"], 5);
    }

    #[test]
    fn every_answer_is_one_line() {
        let mut output = Vec::new();
        serve(
            r#"{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"instances_list"}}"#
                .as_bytes(),
            &mut output,
            "1.2.3",
            |_| Answer::Failed("first line\nsecond line".to_owned()),
        )
        .unwrap();

        let written = String::from_utf8(output).unwrap();
        assert_eq!(written.matches('\n').count(), 1);
        assert!(written.ends_with('\n'));
    }
}
