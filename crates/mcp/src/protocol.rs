use std::{
    collections::HashMap,
    io::{self, BufRead, Write},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, MutexGuard, PoisonError,
    },
    thread,
};

use serde::Deserialize;
use serde_json::{json, Value};

use crate::{
    asked::{Answer, Call},
    tools::{Tool, TOOLS},
};

const VERSIONS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
const SERVER_NAME: &str = "createrington-launcher";
const INSTRUCTIONS: &str = "Tools of the Createrington Launcher, a Minecraft launcher on the player's computer. They answer only while the launcher is open. The player decides in the launcher's settings what an AI client may do, so a tool may be missing, and the launcher may ask the player before it answers.";
const MOST_CALLS_AT_ONCE: usize = 8;

const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;

/// The running launcher, as the process on stdio reaches it.
pub trait Reached: Sync {
    /// Takes a call to the launcher and waits for what it says. `given_up` turns true once the client no longer waits.
    fn called(&self, call: &Call, given_up: &AtomicBool) -> Heard;

    /// The tools the player's permissions keep from an AI client, by name. `None` when no launcher answers.
    fn withheld(&self) -> Option<Vec<String>>;
}

/// What came back for a call.
pub struct Heard {
    pub answer: Answer,
    /// The tools withheld at that moment. `None` when no launcher answered.
    pub withheld: Option<Vec<String>>,
}

#[derive(Deserialize)]
struct Message {
    id: Option<Value>,
    method: Option<String>,
    #[serde(default)]
    params: Value,
}

struct Client<W> {
    output: Mutex<W>,
    // `None` until the client lists the tools: before that it has nothing to list again.
    withheld_when_listed: Mutex<Option<Vec<String>>>,
    calls: Mutex<HashMap<String, Arc<AtomicBool>>>,
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl<W: Write> Client<W> {
    fn write(&self, message: &Value) -> io::Result<()> {
        // One write for the message and its newline: a line torn by another writer is no message.
        let mut line = serde_json::to_vec(message)?;
        line.push(b'\n');
        let mut output = locked(&self.output);
        output.write_all(&line)?;
        output.flush()
    }

    fn begin(&self, id: &Value) -> Arc<AtomicBool> {
        let given_up = Arc::new(AtomicBool::new(false));
        locked(&self.calls).insert(id.to_string(), Arc::clone(&given_up));
        given_up
    }

    fn give_up(&self, id: &Value) {
        if let Some(given_up) = locked(&self.calls).get(&id.to_string()) {
            given_up.store(true, Ordering::Relaxed);
        }
    }

    fn give_up_all(&self) {
        for given_up in locked(&self.calls).values() {
            given_up.store(true, Ordering::Relaxed);
        }
    }

    fn finish(&self, id: Value, given_up: &AtomicBool, heard: Heard) -> io::Result<()> {
        locked(&self.calls).remove(&id.to_string());
        // A client that took its call back, or is gone, reads no answer to it.
        if given_up.load(Ordering::Relaxed) {
            return Ok(());
        }
        self.write(&result(id, tool_result(heard.answer)))?;
        if heard.withheld.is_some_and(|now| self.lists_other_than(now)) {
            self.write(&json!({ "jsonrpc": "2.0", "method": "notifications/tools/list_changed" }))?;
        }
        Ok(())
    }

    fn lists_other_than(&self, now: Vec<String>) -> bool {
        let mut listed = locked(&self.withheld_when_listed);
        match listed.as_ref() {
            Some(before) if *before != now => {
                *listed = Some(now);
                true
            }
            _ => false,
        }
    }

    fn listed(&self, launcher: &impl Reached) -> Value {
        // Without a launcher to ask, every tool is told: a call then says that the launcher is not open.
        let withheld = launcher.withheld().unwrap_or_default();
        let tools: Vec<Value> = TOOLS
            .iter()
            .filter(|tool| !tool.is_among(&withheld))
            .map(Tool::listed)
            .collect();
        *locked(&self.withheld_when_listed) = Some(withheld);
        json!({ "tools": tools })
    }
}

enum Request {
    Answered(Value),
    Unanswered,
    Listing(Value),
    Call { id: Value, call: Call },
    TakenBack(Value),
}

/// Answers the requests of an AI client, one JSON message a line, until `input` ends. A call is taken to `launcher` on a thread of its own, so the client is heard while it waits: one it takes back, and every one still waiting when the input ends, is given up. Nothing but messages is written to `output`.
pub fn serve(
    input: impl BufRead,
    output: impl Write + Send,
    version: &str,
    launcher: &impl Reached,
) -> io::Result<()> {
    let client = Client {
        output: Mutex::new(output),
        withheld_when_listed: Mutex::new(None),
        calls: Mutex::new(HashMap::new()),
    };
    let client = &client;
    thread::scope(|scope| {
        let served = (|| {
            for line in input.lines() {
                let line = line?;
                if line.trim().is_empty() {
                    continue;
                }
                match request_of(&line, version) {
                    Request::Answered(answer) => client.write(&answer)?,
                    Request::Unanswered => {}
                    Request::Listing(id) => client.write(&result(id, client.listed(launcher)))?,
                    Request::TakenBack(id) => client.give_up(&id),
                    Request::Call { id, call } => {
                        let given_up = client.begin(&id);
                        let answer = move || {
                            let heard = launcher.called(&call, &given_up);
                            // A write that fails here fails for the reader of the input too, which ends the serving.
                            let _ = client.finish(id, &given_up, heard);
                        };
                        if locked(&client.calls).len() > MOST_CALLS_AT_ONCE {
                            answer();
                        } else {
                            scope.spawn(answer);
                        }
                    }
                }
            }
            Ok(())
        })();
        client.give_up_all();
        served
    })
}

fn request_of(line: &str, version: &str) -> Request {
    let Ok(message) = serde_json::from_str::<Message>(line) else {
        return Request::Answered(failure(Value::Null, PARSE_ERROR, "Parse error"));
    };
    let Some(method) = message.method else {
        return Request::Unanswered;
    };
    // A message without an id is a notification and never gets an answer.
    let Some(id) = message.id else {
        return match (method.as_str(), message.params.get("requestId")) {
            ("notifications/cancelled", Some(taken_back)) => Request::TakenBack(taken_back.clone()),
            _ => Request::Unanswered,
        };
    };
    if !id.is_string() && !id.is_number() {
        return Request::Answered(failure(Value::Null, INVALID_REQUEST, "Invalid request"));
    }
    match method.as_str() {
        "initialize" => Request::Answered(result(id, initialized(&message.params, version))),
        "ping" => Request::Answered(result(id, json!({}))),
        "tools/list" => Request::Listing(id),
        "tools/call" => match called(message.params) {
            Ok(call) => Request::Call { id, call },
            Err(why) => Request::Answered(failure(id, INVALID_PARAMS, &why)),
        },
        _ => Request::Answered(failure(id, METHOD_NOT_FOUND, "Method not found")),
    }
}

fn initialized(params: &Value, version: &str) -> Value {
    let asked = params.get("protocolVersion").and_then(Value::as_str);
    let spoken = asked
        .and_then(|asked| VERSIONS.iter().find(|known| **known == asked))
        .unwrap_or(&VERSIONS[0]);
    json!({
        "protocolVersion": spoken,
        "capabilities": { "tools": { "listChanged": true } },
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
    use std::{
        io::{Cursor, Read},
        time::{Duration, Instant},
    };

    use super::*;

    const DIAGNOSTICS: &str = "diagnostics";

    struct Launcher<F> {
        called: F,
        withheld: Arc<Mutex<Option<Vec<String>>>>,
    }

    impl<F: Fn(&Call, &AtomicBool) -> Answer + Sync> Launcher<F> {
        fn answering(called: F) -> Self {
            Self {
                called,
                withheld: Arc::new(Mutex::new(Some(Vec::new()))),
            }
        }

        fn withholding(self, withheld: Option<&[&str]>) -> Self {
            *locked(&self.withheld) = withheld.map(names);
            self
        }
    }

    impl<F: Fn(&Call, &AtomicBool) -> Answer + Sync> Reached for Launcher<F> {
        fn called(&self, call: &Call, given_up: &AtomicBool) -> Heard {
            let answer = (self.called)(call, given_up);
            Heard {
                answer,
                withheld: self.withheld(),
            }
        }

        fn withheld(&self) -> Option<Vec<String>> {
            locked(&self.withheld).clone()
        }
    }

    fn names(tools: &[&str]) -> Vec<String> {
        tools.iter().map(|name| (*name).to_owned()).collect()
    }

    fn unasked(_: &Call, _: &AtomicBool) -> Answer {
        panic!("the launcher was asked")
    }

    fn until_given_up(_: &Call, given_up: &AtomicBool) -> Answer {
        let started = Instant::now();
        while !given_up.load(Ordering::Relaxed) && started.elapsed() < Duration::from_secs(5) {
            thread::sleep(Duration::from_millis(2));
        }
        Answer::Done(json!("answered after all"))
    }

    #[derive(Clone, Default)]
    struct Written(Arc<Mutex<Vec<u8>>>);

    impl Write for Written {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            locked(&self.0).extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl Written {
        fn lines(&self) -> Vec<Value> {
            String::from_utf8(locked(&self.0).clone())
                .unwrap()
                .lines()
                .map(|line| serde_json::from_str(line).unwrap())
                .collect()
        }
    }

    // A client that closes its input only once it has read as many messages as it waits for.
    struct Waiting {
        sent: Cursor<Vec<u8>>,
        written: Written,
        messages: usize,
    }

    impl Read for Waiting {
        fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
            let read = self.fill_buf()?.read(into)?;
            self.consume(read);
            Ok(read)
        }
    }

    impl BufRead for Waiting {
        fn fill_buf(&mut self) -> io::Result<&[u8]> {
            if self.sent.fill_buf()?.is_empty() {
                let started = Instant::now();
                while self.written.lines().len() < self.messages
                    && started.elapsed() < Duration::from_secs(5)
                {
                    thread::sleep(Duration::from_millis(2));
                }
            }
            self.sent.fill_buf()
        }

        fn consume(&mut self, read: usize) {
            self.sent.consume(read);
        }
    }

    fn served(input: &str, messages: usize, launcher: &impl Reached) -> Vec<Value> {
        let written = Written::default();
        // A last line without its end is not read before the wait for its own answer.
        let sent = format!("{}\n", input.trim_end_matches('\n'));
        let client = Waiting {
            sent: Cursor::new(sent.into_bytes()),
            written: written.clone(),
            messages,
        };
        serve(client, written.clone(), "1.2.3", launcher).unwrap();
        written.lines()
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
            3,
            &Launcher::answering(unasked),
        );

        assert_eq!(answers.len(), 3);
        assert_eq!(answers[0]["id"], 1);
        assert_eq!(answers[0]["result"]["protocolVersion"], "2025-06-18");
        assert_eq!(answers[0]["result"]["serverInfo"]["version"], "1.2.3");
        assert_eq!(
            answers[0]["result"]["capabilities"],
            json!({ "tools": { "listChanged": true } })
        );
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
            1,
            &Launcher::answering(unasked),
        );
        assert_eq!(answers[0]["result"]["protocolVersion"], VERSIONS[0]);
    }

    fn names_listed(launcher: &impl Reached) -> Vec<String> {
        let answers = served(
            r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#,
            1,
            launcher,
        );
        answers[0]["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|tool| tool["name"].as_str().unwrap().to_owned())
            .collect()
    }

    #[test]
    fn a_tool_the_player_keeps_from_ai_clients_is_not_told_and_all_are_while_no_launcher_answers() {
        let withholding = Launcher::answering(unasked).withholding(Some(&[DIAGNOSTICS]));
        let listed = names_listed(&withholding);
        assert_eq!(listed.len(), TOOLS.len() - 1);
        assert!(!listed.iter().any(|name| name == DIAGNOSTICS));

        let closed = Launcher::answering(unasked).withholding(None);
        assert_eq!(names_listed(&closed).len(), TOOLS.len());
    }

    #[test]
    fn a_client_is_told_to_list_the_tools_again_once_other_ones_are_withheld_than_it_listed() {
        const LIST: &str = r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#;
        const CALL: &str =
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"instances_list"}}"#;
        let changed = json!({ "jsonrpc": "2.0", "method": "notifications/tools/list_changed" });

        let same =
            Launcher::answering(|_, _| Answer::Done(json!([]))).withholding(Some(&[DIAGNOSTICS]));
        let answers = served(&format!("{LIST}\n{CALL}\n"), 2, &same);
        assert_eq!(answers.len(), 2);
        assert_eq!(answers[1]["id"], 2);

        let withheld = Arc::new(Mutex::new(Some(names(&[DIAGNOSTICS]))));
        let allowed_meanwhile = Launcher {
            called: {
                let withheld = Arc::clone(&withheld);
                move |_: &Call, _: &AtomicBool| {
                    *locked(&withheld) = Some(Vec::new());
                    Answer::Done(json!([]))
                }
            },
            withheld,
        };
        let answers = served(&format!("{LIST}\n{CALL}\n"), 3, &allowed_meanwhile);
        assert_eq!(answers.len(), 3);
        assert_eq!(
            answers[0]["result"]["tools"].as_array().unwrap().len(),
            TOOLS.len() - 1
        );
        assert_eq!(answers[1]["id"], 2);
        assert_eq!(answers[2], changed);

        let never_listed =
            Launcher::answering(|_, _| Answer::Done(json!([]))).withholding(Some(&[DIAGNOSTICS]));
        assert_eq!(served(&format!("{CALL}\n"), 1, &never_listed).len(), 1);
    }

    #[test]
    fn a_launcher_that_cannot_tell_what_is_withheld_changes_nothing_about_what_was_listed() {
        const LIST: &str = r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#;
        const CALL: &str =
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"instances_list"}}"#;
        let withheld = Arc::new(Mutex::new(Some(names(&[DIAGNOSTICS]))));
        let starting_again = Launcher {
            called: {
                let withheld = Arc::clone(&withheld);
                move |_: &Call, _: &AtomicBool| {
                    *locked(&withheld) = None;
                    Answer::Failed("still starting".to_owned())
                }
            },
            withheld,
        };

        let answers = served(&format!("{LIST}\n{CALL}\n"), 2, &starting_again);

        assert_eq!(answers.len(), 2);
        assert_eq!(answers[1]["id"], 2);
    }

    #[test]
    fn a_call_is_taken_to_the_launcher_and_its_answer_is_the_text() {
        let answers = served(
            r#"{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"instances_list","arguments":{}}}"#,
            1,
            &Launcher::answering(|call, _| {
                assert_eq!(call.name, "instances_list");
                Answer::Done(json!([{ "id": "a", "name": "Créé" }]))
            }),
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
            1,
            &Launcher::answering(|_, _| Answer::Done(json!("Launcher 1.2.3\nWindows 11"))),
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
            1,
            &Launcher::answering(|_, _| Answer::Failed("The launcher is not open.".to_owned())),
        );

        let result = &answers[0]["result"];
        assert_eq!(result["isError"], true);
        assert_eq!(result["content"][0]["text"], "The launcher is not open.");
    }

    #[test]
    fn a_client_is_heard_while_a_call_waits_and_a_call_it_takes_back_is_given_up_unanswered() {
        let answers = served(
            concat!(
                r#"{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"diagnostics"}}"#,
                "\n",
                r#"{"jsonrpc":"2.0","id":8,"method":"ping"}"#,
                "\n",
                r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":7,"reason":"the user stopped it"}}"#,
                "\n",
                r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":99}}"#,
                "\n",
            ),
            1,
            &Launcher::answering(until_given_up),
        );

        assert_eq!(
            answers,
            [json!({ "jsonrpc": "2.0", "id": 8, "result": {} })]
        );
    }

    #[test]
    fn a_call_that_still_waits_when_the_client_is_gone_is_given_up() {
        let answers = served(
            r#"{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"diagnostics"}}"#,
            0,
            &Launcher::answering(until_given_up),
        );
        assert_eq!(answers, [] as [Value; 0]);
    }

    #[test]
    fn calls_are_answered_as_they_finish_and_each_under_its_own_id() {
        let answers = served(
            concat!(
                r#"{"jsonrpc":"2.0","id":"slow","method":"tools/call","params":{"name":"diagnostics"}}"#,
                "\n",
                r#"{"jsonrpc":"2.0","id":"fast","method":"tools/call","params":{"name":"instances_list"}}"#,
                "\n",
            ),
            2,
            &Launcher::answering(|call, _| {
                if call.name == DIAGNOSTICS {
                    thread::sleep(Duration::from_millis(150));
                }
                Answer::Done(json!(call.name))
            }),
        );

        let ids: Vec<&str> = answers
            .iter()
            .map(|answer| answer["id"].as_str().unwrap())
            .collect();
        assert_eq!(ids, ["fast", "slow"]);
        assert_eq!(answers[0]["result"]["content"][0]["text"], "instances_list");
        assert_eq!(answers[1]["result"]["content"][0]["text"], DIAGNOSTICS);
    }

    #[test]
    fn an_unknown_tool_never_reaches_the_launcher() {
        let answers = served(
            r#"{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"settings_save","arguments":{}}}"#,
            1,
            &Launcher::answering(unasked),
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
            3,
            &Launcher::answering(unasked),
        );

        assert_eq!(answers.len(), 3);
        assert_eq!(answers[0]["error"]["code"], PARSE_ERROR);
        assert_eq!(answers[0]["id"], Value::Null);
        assert_eq!(answers[1]["error"]["code"], METHOD_NOT_FOUND);
        assert_eq!(answers[2]["id"], 5);
    }

    #[test]
    fn every_answer_is_one_line() {
        let written = Written::default();
        let client = Waiting {
            sent: Cursor::new(
                concat!(
                    r#"{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"instances_list"}}"#,
                    "\n",
                )
                .as_bytes()
                .to_vec(),
            ),
            written: written.clone(),
            messages: 1,
        };
        let launcher =
            Launcher::answering(|_, _| Answer::Failed("first line\nsecond line".to_owned()));
        serve(client, written.clone(), "1.2.3", &launcher).unwrap();

        let text = String::from_utf8(locked(&written.0).clone()).unwrap();
        assert_eq!(text.matches('\n').count(), 1);
        assert!(text.ends_with('\n'));
    }
}
