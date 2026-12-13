use std::{future::Future, path::PathBuf, sync::atomic::AtomicBool, time::Duration};

use launcher_core::instance::{self, AskError, Question as Asker};

use crate::{
    asked::{Answer, Call, Question, Said},
    asks::PLAYER_ANSWERS_WITHIN,
    permission::Needs,
    protocol::{Heard, Reached},
    tools::Tool,
};

const ANSWERED_WITHIN: Duration = Duration::from_secs(60);
// What a change downloads comes on top of the time its plan and the player's answer take.
const CHANGED_WITHIN: Duration = Duration::from_secs(600);
const TOOLS_TOLD_WITHIN: Duration = Duration::from_secs(5);
const ASKER_LOOKED_FOR_EVERY: Duration = Duration::from_secs(1);
const NOT_OPEN: &str =
    "The Createrington Launcher is not open. Ask the player to open it, then try again.";
const NOT_REACHED: &str = "The Createrington Launcher did not answer. Try again.";
const STARTING: &str = "The Createrington Launcher is still starting. Try again in a moment.";
const QUESTION_TOO_LONG: &str = "The call is longer than the Createrington Launcher reads.";
const ANSWER_TOO_LONG: &str =
    "The answer is too long to hand over. Ask for less at a time, for example one page or one kind.";

/// The launcher that runs on a data folder, reached from the process on stdio. Without a folder there is no launcher to reach.
pub struct Relay {
    data: Option<PathBuf>,
}

impl Relay {
    pub fn new(data: Option<PathBuf>) -> Self {
        Self { data }
    }

    fn asked(
        &self,
        question: &Question,
        within: Duration,
        given_up: &AtomicBool,
    ) -> Result<Said, &'static str> {
        let data = self.data.as_deref().ok_or(NOT_OPEN)?;
        said(instance::ask(data, &question.written(), within, given_up))
    }
}

impl Reached for Relay {
    fn called(&self, call: &Call, given_up: &AtomicBool) -> Heard {
        let question = Question::Call(call.clone());
        match self.asked(&question, answered_within(call), given_up) {
            Ok(said) => Heard {
                answer: said.answer.unwrap_or_else(|| failed(NOT_REACHED)),
                withheld: said.withheld,
            },
            Err(why) => Heard {
                answer: failed(why),
                withheld: None,
            },
        }
    }

    fn withheld(&self) -> Option<Vec<String>> {
        let waiting = AtomicBool::new(false);
        let said = self.asked(&Question::Tools, TOOLS_TOLD_WITHIN, &waiting);
        said.ok().and_then(|said| said.withheld)
    }
}

// A tool that needs a permission may wait for the player's answer in the window on top of its own time.
fn answered_within(call: &Call) -> Duration {
    match Tool::named(&call.name).map(|tool| tool.needs) {
        Some(Needs::Permission(_)) => ANSWERED_WITHIN + PLAYER_ANSWERS_WITHIN,
        Some(Needs::PlanAllowed(_)) => ANSWERED_WITHIN + PLAYER_ANSWERS_WITHIN + CHANGED_WITHIN,
        Some(Needs::Nothing) | None => ANSWERED_WITHIN,
    }
}

/// What a launcher says to a question that comes before it has set up what answers it, in the text `Launcher::answer` hands back. It cannot tell yet which tools are withheld, which is not the same as none.
pub fn answer_while_starting() -> String {
    Said {
        answer: Some(failed(STARTING)),
        withheld: None,
    }
    .written()
}

/// What `answering` comes to, or `None` once the process that asked no longer waits for it: then `answering` is dropped where it stands.
pub async fn unless_the_asker_leaves(
    asker: &Asker,
    answering: impl Future<Output = String>,
) -> Option<String> {
    let left = async {
        loop {
            tokio::time::sleep(ASKER_LOOKED_FOR_EVERY).await;
            if !asker.is_asker_waiting() {
                return;
            }
        }
    };
    tokio::select! {
        answer = answering => Some(answer),
        () = left => None,
    }
}

fn said(asked: Result<String, AskError>) -> Result<Said, &'static str> {
    match asked {
        Ok(said) => serde_json::from_str(&said).map_err(|_| NOT_REACHED),
        Err(AskError::NotRunning) => Err(NOT_OPEN),
        Err(AskError::QuestionTooLong) => Err(QUESTION_TOO_LONG),
        Err(AskError::AnswerTooLong) => Err(ANSWER_TOO_LONG),
        Err(AskError::Refused | AskError::GivenUp | AskError::Io(_)) => Err(NOT_REACHED),
    }
}

fn failed(why: &str) -> Answer {
    Answer::Failed(why.to_owned())
}

#[cfg(test)]
mod tests {
    use std::{
        io,
        sync::{atomic::Ordering, mpsc},
        thread,
    };

    use launcher_core::instance::{Claim, Running, Second};
    use launcher_testing::Scratch;
    use serde_json::json;

    use super::*;

    static WAITING: AtomicBool = AtomicBool::new(false);

    fn call() -> Call {
        Call {
            name: "instances_list".to_owned(),
            arguments: json!({}),
        }
    }

    fn answer_of(heard: Heard) -> Answer {
        heard.answer
    }

    fn first(dir: &Scratch) -> Running {
        let Ok(Claim::First(running)) = instance::claim(dir, &[]) else {
            panic!("the folder has a launcher already");
        };
        running
    }

    #[test]
    fn every_way_a_question_stays_unanswered_is_told_in_its_own_words() {
        let timed_out = AskError::Io(io::ErrorKind::TimedOut.into());
        let told_as = [
            (AskError::NotRunning, NOT_OPEN),
            (AskError::QuestionTooLong, QUESTION_TOO_LONG),
            (AskError::AnswerTooLong, ANSWER_TOO_LONG),
            (AskError::Refused, NOT_REACHED),
            (AskError::GivenUp, NOT_REACHED),
            (timed_out, NOT_REACHED),
        ];
        for (error, sentence) in told_as {
            assert_eq!(said(Err(error)), Err(sentence));
        }
        let sentences = [
            NOT_OPEN,
            QUESTION_TOO_LONG,
            ANSWER_TOO_LONG,
            NOT_REACHED,
            STARTING,
        ];
        for (at, sentence) in sentences.iter().enumerate() {
            assert!(!sentences[..at].contains(sentence));
        }
    }

    #[test]
    fn what_the_launcher_said_is_handed_on_and_what_is_no_answer_is_not() {
        let done = Said {
            answer: Some(Answer::Done(json!([{ "id": "a" }]))),
            withheld: Some(vec!["diagnostics".to_owned()]),
        };
        assert_eq!(said(Ok(done.written())), Ok(done));

        assert_eq!(said(Ok("not an answer".to_owned())), Err(NOT_REACHED));
        assert_eq!(said(Ok(String::new())), Err(NOT_REACHED));
    }

    #[test]
    fn a_launcher_that_is_still_starting_says_so_and_withholds_nothing_it_can_name() {
        let starting = said(Ok(answer_while_starting())).unwrap();
        assert_eq!(starting.answer, Some(failed(STARTING)));
        assert_eq!(starting.withheld, None);

        let dir = Scratch::new("mcp-relay-starting");
        let relay = Relay::new(Some(dir.to_path_buf()));
        let running = first(&dir);
        let serving = thread::spawn(move || {
            for _ in 0..2 {
                running
                    .wait_for_second(|second| {
                        if let Second::Asked(asker) = second {
                            asker.answer(answer_while_starting()).unwrap();
                        }
                    })
                    .unwrap();
            }
            running
        });

        let heard = relay.called(&call(), &WAITING);
        assert_eq!(heard.answer, failed(STARTING));
        assert_eq!(heard.withheld, None);
        assert_eq!(relay.withheld(), None);
        drop(serving.join().unwrap());
    }

    #[test]
    fn a_tool_that_may_ask_the_player_is_waited_for_longer_than_one_that_never_does() {
        let asks = Call {
            name: "diagnostics".to_owned(),
            arguments: json!({}),
        };
        assert_eq!(answered_within(&call()), ANSWERED_WITHIN);
        assert_eq!(
            answered_within(&asks),
            ANSWERED_WITHIN + PLAYER_ANSWERS_WITHIN
        );
    }

    #[test]
    fn a_question_reaches_the_launcher_that_runs_on_the_folder_and_nobody_without_one() {
        let nowhere = Relay::new(None);
        assert_eq!(
            answer_of(nowhere.called(&call(), &WAITING)),
            failed(NOT_OPEN)
        );
        assert_eq!(nowhere.withheld(), None);

        let dir = Scratch::new("mcp-relay");
        let relay = Relay::new(Some(dir.to_path_buf()));
        let closed = relay.called(&call(), &WAITING);
        assert_eq!(closed.withheld, None);
        assert_eq!(closed.answer, failed(NOT_OPEN));
        assert_eq!(relay.withheld(), None);

        let running = first(&dir);
        let serving = thread::spawn(move || {
            for _ in 0..2 {
                running
                    .wait_for_second(|second| {
                        let Second::Asked(asker) = second else {
                            return;
                        };
                        let answer = match serde_json::from_str(asker.text()).unwrap() {
                            Question::Call(asked) => {
                                Some(Answer::Done(json!({ "called": asked.name })))
                            }
                            Question::Tools => None,
                        };
                        let said = Said {
                            answer,
                            withheld: Some(vec!["diagnostics".to_owned()]),
                        };
                        asker.answer(said.written()).unwrap();
                    })
                    .unwrap();
            }
            running
        });

        let heard = relay.called(&call(), &WAITING);
        assert_eq!(
            heard.answer,
            Answer::Done(json!({ "called": "instances_list" }))
        );
        assert_eq!(heard.withheld, Some(vec!["diagnostics".to_owned()]));
        assert_eq!(relay.withheld(), Some(vec!["diagnostics".to_owned()]));
        drop(serving.join().unwrap());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn what_the_launcher_is_doing_for_an_asker_that_left_is_dropped() {
        let dir = Scratch::new("mcp-asker-left");
        let running = first(&dir);
        let given_up = std::sync::Arc::new(AtomicBool::new(false));
        let asking = {
            let relay = Relay::new(Some(dir.to_path_buf()));
            let given_up = std::sync::Arc::clone(&given_up);
            thread::spawn(move || relay.called(&call(), &given_up).answer)
        };
        let (hand_over, handed) = mpsc::channel();
        running
            .wait_for_second(move |second| {
                if let Second::Asked(asker) = second {
                    hand_over.send(asker).unwrap();
                }
            })
            .unwrap();
        let asker = handed.recv_timeout(Duration::from_secs(5)).unwrap();

        let answered = unless_the_asker_leaves(&asker, async { "done".to_owned() }).await;
        assert_eq!(answered.as_deref(), Some("done"));

        given_up.store(true, Ordering::Relaxed);
        assert_eq!(asking.join().unwrap(), failed(NOT_REACHED));
        let never = std::future::pending::<String>();
        assert_eq!(unless_the_asker_leaves(&asker, never).await, None);
        drop(running);
    }
}
