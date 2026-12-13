use std::{path::Path, time::Duration};

use launcher_core::instance::{self, AskError};

use crate::asked::{Answer, Call};

const ANSWERED_WITHIN: Duration = Duration::from_secs(60);
const NOT_OPEN: &str =
    "The Createrington Launcher is not open. Ask the player to open it, then try again.";
const NOT_REACHED: &str = "The Createrington Launcher did not answer. Try again.";
const STARTING: &str = "The Createrington Launcher is still starting. Try again in a moment.";
const QUESTION_TOO_LONG: &str = "The call is longer than the Createrington Launcher reads.";
const ANSWER_TOO_LONG: &str =
    "The answer is too long to hand over. Ask for less at a time, for example one page or one kind.";

/// Takes a call to the launcher that runs on the data folder `data` and tells what it answered, or in words for the model why it did not. `None` is a computer where the launcher has no data folder to look in.
pub fn relayed(data: Option<&Path>, call: &Call) -> Answer {
    let Some(data) = data else {
        return failed(NOT_OPEN);
    };
    let Ok(question) = serde_json::to_string(call) else {
        return failed(NOT_REACHED);
    };
    told(instance::ask(data, &question, ANSWERED_WITHIN))
}

/// What a launcher says to a call that comes before it has set up what answers it, in the text `Launcher::answer` hands back.
pub fn answer_while_starting() -> String {
    failed(STARTING).written()
}

fn told(asked: Result<String, AskError>) -> Answer {
    match asked {
        Ok(answer) => serde_json::from_str(&answer).unwrap_or_else(|_| failed(NOT_REACHED)),
        Err(AskError::NotRunning) => failed(NOT_OPEN),
        Err(AskError::QuestionTooLong) => failed(QUESTION_TOO_LONG),
        Err(AskError::AnswerTooLong) => failed(ANSWER_TOO_LONG),
        Err(AskError::Refused | AskError::Io(_)) => failed(NOT_REACHED),
    }
}

fn failed(why: &str) -> Answer {
    Answer::Failed(why.to_owned())
}

#[cfg(test)]
mod tests {
    use std::{io, thread};

    use launcher_core::instance::{Claim, Second};
    use launcher_testing::Scratch;
    use serde_json::json;

    use super::*;

    fn call() -> Call {
        Call {
            name: "instances_list".to_owned(),
            arguments: json!({}),
        }
    }

    #[test]
    fn every_way_a_call_stays_unanswered_is_told_in_its_own_words() {
        let timed_out = AskError::Io(io::ErrorKind::TimedOut.into());
        let told_as = [
            (AskError::NotRunning, NOT_OPEN),
            (AskError::QuestionTooLong, QUESTION_TOO_LONG),
            (AskError::AnswerTooLong, ANSWER_TOO_LONG),
            (AskError::Refused, NOT_REACHED),
            (timed_out, NOT_REACHED),
        ];
        for (error, sentence) in told_as {
            assert_eq!(told(Err(error)), failed(sentence));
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
        let done = Answer::Done(json!([{ "id": "a" }]));
        assert_eq!(told(Ok(done.written())), done);

        let refused = Answer::Failed("The player has not turned on AI clients.".to_owned());
        assert_eq!(told(Ok(refused.written())), refused);

        assert_eq!(told(Ok("not an answer".to_owned())), failed(NOT_REACHED));
        assert_eq!(told(Ok(String::new())), failed(NOT_REACHED));
    }

    #[test]
    fn a_launcher_that_is_still_starting_says_so_in_an_answer_the_asker_reads() {
        assert_eq!(told(Ok(answer_while_starting())), failed(STARTING));
    }

    #[test]
    fn a_call_reaches_the_launcher_that_runs_on_the_folder_and_nobody_without_one() {
        assert_eq!(relayed(None, &call()), failed(NOT_OPEN));

        let dir = Scratch::new("mcp-relay");
        assert_eq!(relayed(Some(&dir), &call()), failed(NOT_OPEN));

        let Ok(Claim::First(running)) = instance::claim(&dir, &[]) else {
            panic!("the folder has a launcher already");
        };
        let serving = thread::spawn(move || {
            running
                .wait_for_second(|second| {
                    if let Second::Asked(question) = second {
                        let asked: Call = serde_json::from_str(question.text()).unwrap();
                        let heard = Answer::Done(json!({ "called": asked.name }));
                        question.answer(heard.written()).unwrap();
                    }
                })
                .unwrap();
            running
        });

        assert_eq!(
            relayed(Some(&dir), &call()),
            Answer::Done(json!({ "called": "instances_list" }))
        );
        drop(serving.join().unwrap());
    }
}
