use std::{
    fs::{self, File, TryLockError},
    io::{self, Read, Write},
    net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream},
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};

const LOCK_FILE: &str = "launcher.lock";
const PORT_FILE: &str = "launcher.port";
const TOKEN_FILE: &str = "launcher.token";
const PORT_READ_ATTEMPTS: u32 = 10;
const PORT_READ_INTERVAL: Duration = Duration::from_millis(100);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(1);
const ARGS_TIMEOUT: Duration = Duration::from_secs(2);
const ARGS_MAX_BYTES: u64 = 64 * 1024;
const ANSWER_TIMEOUT: Duration = Duration::from_secs(5);
const ANSWER_MAX_BYTES: u64 = 4 * 1024 * 1024;
const REFUSED_RETRY_DELAY: Duration = Duration::from_millis(200);
const STILL_WANTED_CHECKED_EVERY: Duration = Duration::from_millis(200);

/// The answer to asking to be the only launcher of a folder.
pub enum Claim {
    First(Running),
    /// Another launcher is running on this folder. `notified` tells whether it could be handed this launcher's arguments, which also shows its window.
    Second {
        notified: bool,
    },
}

/// Held by the one running launcher of a folder. Dropping it lets the next one start.
pub struct Running {
    _lock: File,
    listener: TcpListener,
    token: String,
}

#[derive(Serialize, Deserialize)]
struct Handover {
    token: String,
    #[serde(default)]
    args: Vec<String>,
    #[serde(default)]
    question: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Reply {
    Answer(String),
    Refused,
    TooLong,
}

/// What another process of this folder's owner wants from the running launcher.
pub enum Second {
    /// A launcher was started again, with these arguments. None from a sender without the token.
    Started(Vec<String>),
    /// A question that waits for its answer.
    Asked(Question),
}

/// A question from a process that read this launcher's token. Dropping it leaves the asker without an answer.
pub struct Question {
    text: String,
    stream: TcpStream,
}

impl Question {
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Whether the asker still waits for its answer. Found out by sending it a space, which an asker reads past, so one that has gone is known only at the second call after it left.
    pub fn is_asker_waiting(&self) -> bool {
        let mut stream = &self.stream;
        stream.set_write_timeout(Some(ANSWER_TIMEOUT)).is_ok() && stream.write_all(b" ").is_ok()
    }

    /// An answer longer than an asker reads is not sent: the asker is told so in its place, and so is the caller.
    pub fn answer(self, answer: String) -> io::Result<()> {
        let written = serde_json::to_vec(&Reply::Answer(answer))?;
        if exceeds(&written, ANSWER_MAX_BYTES) {
            reply(&self.stream, &Reply::TooLong)?;
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "the answer is longer than an asker reads",
            ));
        }
        write_within(&self.stream, &written, ANSWER_TIMEOUT)
    }
}

/// Why a question to the running launcher has no answer.
#[derive(Debug, thiserror::Error)]
pub enum AskError {
    #[error("no launcher is running on this folder")]
    NotRunning,
    #[error("the running launcher did not accept the question")]
    Refused,
    #[error("the question is longer than the running launcher reads")]
    QuestionTooLong,
    #[error("the answer is longer than an asker reads")]
    AnswerTooLong,
    #[error("the answer is no longer wanted")]
    GivenUp,
    #[error("the running launcher could not be asked: {0}")]
    Io(#[from] io::Error),
}

// `on_second` answers a question on this thread. In a debug build an answer that changes content needs more than the 2 MiB a thread gets by default, which ends the launcher.
const SECOND_STACK: usize = 16 * 1024 * 1024;

impl Running {
    /// Blocks until another process connects on the same folder, then hands `on_second` what it sent: the arguments of a launcher that was started again, or a question. It is read on a thread of its own and within `ARGS_TIMEOUT` for all of it, so a sender that takes its time keeps no later one waiting. Arguments and a question count only from a sender that read this launcher's token from the folder, which only the folder's owner can: a question from any other sender is refused and `on_second` is not called, and any other sender, one that sent nothing and one that did not finish in time hand over no arguments and only bring the window forward.
    pub fn wait_for_second(
        &self,
        on_second: impl FnOnce(Second) + Send + 'static,
    ) -> io::Result<()> {
        let (stream, _) = self.listener.accept()?;
        let token = self.token.clone();
        thread::Builder::new()
            .name("second-launcher".to_owned())
            .stack_size(SECOND_STACK)
            .spawn(move || {
                if let Some(second) = read_second(stream, &token) {
                    on_second(second);
                }
            })?;
        Ok(())
    }
}

/// Claims the lock in `dir`. Each channel has a folder of its own, so channels do not block each other. When another launcher holds it, `args` are handed to that one.
pub fn claim(dir: &Path, args: &[String]) -> io::Result<Claim> {
    fs::create_dir_all(dir)?;
    let port_file = dir.join(PORT_FILE);
    let token_file = dir.join(TOKEN_FILE);
    let lock = File::create(dir.join(LOCK_FILE))?;

    match lock.try_lock() {
        Ok(()) => {
            // An asker reads the port, then the token: the port of the launcher before may be another program's by now, and it must not be sent the new token.
            let _ = fs::remove_file(&port_file);
            let token = uuid::Uuid::new_v4().simple().to_string();
            write_private(&token_file, &token)?;
            let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
            fs::write(&port_file, listener.local_addr()?.port().to_string())?;
            Ok(Claim::First(Running {
                _lock: lock,
                listener,
                token,
            }))
        }
        Err(TryLockError::WouldBlock) => {
            let token = fs::read_to_string(&token_file).unwrap_or_default();
            let notified = notify_first(&port_file, token.trim(), args);
            Ok(Claim::Second { notified })
        }
        Err(TryLockError::Error(error)) => Err(error),
    }
}

#[cfg(unix)]
fn write_private(path: &Path, contents: &str) -> io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt;

    // Removed first because the mode counts only for a file the open makes: a file that is there already would keep its wider permissions.
    let _ = fs::remove_file(path);
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    file.write_all(contents.as_bytes())
}

#[cfg(not(unix))]
fn write_private(path: &Path, contents: &str) -> io::Result<()> {
    fs::write(path, contents)
}

fn notify_first(port_file: &Path, token: &str, args: &[String]) -> bool {
    for attempt in 0..PORT_READ_ATTEMPTS {
        if attempt > 0 {
            thread::sleep(PORT_READ_INTERVAL);
        }
        let Some(port) = read_port(port_file) else {
            continue;
        };
        let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
        if let Ok(stream) = TcpStream::connect_timeout(&address, CONNECT_TIMEOUT) {
            if let Err(error) = send_args(stream, token, args) {
                log::warn!("the running launcher could not be handed the arguments: {error}");
            }
            return true;
        }
    }
    false
}

/// Asks the launcher that runs on `dir` and waits up to `within` for its answer, or until `given_up` turns true, which also tells the launcher that nobody waits any more. The question reaches no launcher but the one whose token is in the folder.
pub fn ask(
    dir: &Path,
    question: &str,
    within: Duration,
    given_up: &AtomicBool,
) -> Result<String, AskError> {
    match ask_once(dir, question, within, given_up) {
        // A launcher that is starting has written its port and the asker may still have read the token of the one before.
        Err(AskError::Refused) => {
            thread::sleep(REFUSED_RETRY_DELAY);
            ask_once(dir, question, within, given_up)
        }
        answered => answered,
    }
}

fn ask_once(
    dir: &Path,
    question: &str,
    within: Duration,
    given_up: &AtomicBool,
) -> Result<String, AskError> {
    let port = read_port(&dir.join(PORT_FILE)).ok_or(AskError::NotRunning)?;
    let token = fs::read_to_string(dir.join(TOKEN_FILE)).map_err(|_| AskError::NotRunning)?;
    let handover = serde_json::to_vec(&Handover {
        token: token.trim().to_owned(),
        args: Vec::new(),
        question: Some(question.to_owned()),
    })
    .map_err(io::Error::from)?;
    // The launcher reads no further, and what it cannot read it takes for a launcher that was started again.
    if exceeds(&handover, ARGS_MAX_BYTES) {
        return Err(AskError::QuestionTooLong);
    }
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let stream =
        TcpStream::connect_timeout(&address, CONNECT_TIMEOUT).map_err(|_| AskError::NotRunning)?;
    write_within(&stream, &handover, ARGS_TIMEOUT)?;
    let wanted = || !given_up.load(Ordering::Relaxed);
    let Some(bytes) = read_all(&stream, ANSWER_MAX_BYTES, within, &wanted)? else {
        return Err(AskError::GivenUp);
    };
    // Nothing, or something that is no reply, came from a program that took the port of a launcher that is gone.
    match serde_json::from_slice(&bytes) {
        Ok(Reply::Answer(answer)) => Ok(answer),
        Ok(Reply::Refused) => Err(AskError::Refused),
        Ok(Reply::TooLong) => Err(AskError::AnswerTooLong),
        Err(_) => Err(AskError::NotRunning),
    }
}

fn send_args(stream: TcpStream, token: &str, args: &[String]) -> io::Result<()> {
    let handover = Handover {
        token: token.to_owned(),
        args: args.to_vec(),
        question: None,
    };
    write_within(&stream, &serde_json::to_vec(&handover)?, ARGS_TIMEOUT)
}

fn reply(stream: &TcpStream, reply: &Reply) -> io::Result<()> {
    write_within(stream, &serde_json::to_vec(reply)?, ANSWER_TIMEOUT)
}

fn write_within(mut stream: &TcpStream, bytes: &[u8], within: Duration) -> io::Result<()> {
    stream.set_write_timeout(Some(within))?;
    stream.write_all(bytes)?;
    stream.shutdown(Shutdown::Write)
}

fn exceeds(bytes: &[u8], most: u64) -> bool {
    u64::try_from(bytes.len()).map_or(true, |length| length > most)
}

/// Everything a sender writes until it is done, or `None` once `wanted` says no.
fn read_all(
    stream: &TcpStream,
    most: u64,
    within: Duration,
    wanted: &dyn Fn() -> bool,
) -> io::Result<Option<Vec<u8>>> {
    let deadline = Instant::now() + within;
    let mut sent = stream.take(most);
    let mut bytes = Vec::new();
    let mut chunk = [0; 4096];
    loop {
        if !wanted() {
            return Ok(None);
        }
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        stream.set_read_timeout(Some(left.min(STILL_WANTED_CHECKED_EVERY)))?;
        match sent.read(&mut chunk) {
            Ok(0) => break,
            Ok(read) => bytes.extend_from_slice(&chunk[..read]),
            // A read that ran out of its slice of the time says so as one of these two, by system.
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::Interrupted
                        | io::ErrorKind::WouldBlock
                        | io::ErrorKind::TimedOut
                ) => {}
            Err(error) => return Err(error),
        }
    }
    Ok(Some(bytes))
}

fn read_second(stream: TcpStream, token: &str) -> Option<Second> {
    let handover = match read_handover(&stream) {
        Ok(Some(handover)) => handover,
        Ok(None) | Err(_) => return Some(Second::Started(Vec::new())),
    };
    let known = handover.token == token;
    match handover.question {
        Some(text) if known => Some(Second::Asked(Question { text, stream })),
        Some(_) => {
            log::warn!("a process without this folder's token asked a question, refusing it");
            let _ = reply(&stream, &Reply::Refused);
            None
        }
        None if known => Some(Second::Started(handover.args)),
        None => {
            log::warn!(
                "a launcher without this folder's token asked for a start, showing the window only"
            );
            Some(Second::Started(Vec::new()))
        }
    }
}

fn read_handover(stream: &TcpStream) -> io::Result<Option<Handover>> {
    let bytes = read_all(stream, ARGS_MAX_BYTES, ARGS_TIMEOUT, &|| true)?.unwrap_or_default();
    if bytes.is_empty() {
        return Ok(None);
    }
    Ok(Some(serde_json::from_slice(&bytes)?))
}

fn read_port(port_file: &Path) -> Option<u16> {
    fs::read_to_string(port_file).ok()?.trim().parse().ok()
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use launcher_testing::Scratch;

    use super::*;

    const LOCK_RELEASED_WITHIN: Duration = Duration::from_secs(10);
    const LOCK_RETRY_INTERVAL: Duration = Duration::from_millis(20);

    fn first(dir: &Path) -> Running {
        let deadline = Instant::now() + LOCK_RELEASED_WITHIN;
        loop {
            if lock_is_free(dir) {
                let _ = fs::remove_file(dir.join(PORT_FILE));
                if let Claim::First(running) = claim(dir, &[]).unwrap() {
                    return running;
                }
            }
            assert!(Instant::now() < deadline, "the lock must be free");
            thread::sleep(LOCK_RETRY_INTERVAL);
        }
    }

    fn next_second(running: &Running) -> Vec<String> {
        let (told, heard) = mpsc::channel();
        running
            .wait_for_second(move |second| told.send(args_of(second)).unwrap())
            .unwrap();
        heard.recv().unwrap()
    }

    fn args_of(second: Second) -> Vec<String> {
        match second {
            Second::Started(args) => args,
            Second::Asked(question) => panic!("asked {}", question.text()),
        }
    }

    fn answering(running: Running, answer_of: fn(&str) -> String) -> thread::JoinHandle<Running> {
        thread::spawn(move || {
            let (told, heard) = mpsc::channel();
            running
                .wait_for_second(move |second| {
                    if let Second::Asked(question) = second {
                        let answer = answer_of(question.text());
                        question.answer(answer).unwrap();
                    }
                    told.send(()).unwrap();
                })
                .unwrap();
            let _ = heard.recv_timeout(Duration::from_secs(1));
            running
        })
    }

    const WITHIN: Duration = Duration::from_secs(5);
    static WAITING: AtomicBool = AtomicBool::new(false);

    fn lock_is_free(dir: &Path) -> bool {
        match File::create(dir.join(LOCK_FILE)) {
            Ok(probe) => probe.try_lock().is_ok(),
            Err(_) => true,
        }
    }

    #[test]
    fn second_launcher_is_refused_and_wakes_the_first() {
        let dir = Scratch::new("second");
        let running = first(&dir);

        assert!(matches!(
            claim(&dir, &[]).unwrap(),
            Claim::Second { notified: true }
        ));
        assert!(next_second(&running).is_empty());
        drop(running);
    }

    #[test]
    fn second_launcher_hands_its_arguments_to_the_first() {
        let dir = Scratch::new("arguments");
        let running = first(&dir);
        let args = ["--play".to_owned(), "Créé pack".to_owned()];

        assert!(matches!(
            claim(&dir, &args).unwrap(),
            Claim::Second { notified: true }
        ));
        assert_eq!(next_second(&running), args);
        drop(running);
    }

    #[test]
    fn first_launcher_reads_no_arguments_from_a_launcher_that_sends_none() {
        let dir = Scratch::new("silent");
        let running = first(&dir);
        let port = read_port(&dir.join("launcher.port")).unwrap();
        drop(TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap());

        assert!(next_second(&running).is_empty());
        let mut garbled = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        garbled.write_all(b"not json").unwrap();
        drop(garbled);
        assert!(next_second(&running).is_empty());
        drop(running);
    }

    #[test]
    fn first_launcher_ignores_arguments_from_a_sender_without_its_token() {
        let dir = Scratch::new("stranger");
        let running = first(&dir);
        let port = read_port(&dir.join("launcher.port")).unwrap();
        let args = ["--play".to_owned(), "abc".to_owned()];

        let stranger = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        send_args(stranger, "guessed", &args).unwrap();
        assert!(next_second(&running).is_empty());
        let bare = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        send_args(bare, "", &args).unwrap();
        assert!(next_second(&running).is_empty());
        drop(running);
    }

    #[test]
    fn a_sender_that_takes_its_time_keeps_no_later_launcher_waiting_and_is_given_up() {
        let dir = Scratch::new("trickle");
        let running = first(&dir);
        let port = read_port(&dir.join("launcher.port")).unwrap();
        let mut slow = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        let trickling = thread::spawn(move || {
            for _ in 0..40 {
                if slow.write_all(b" ").is_err() {
                    break;
                }
                thread::sleep(Duration::from_millis(200));
            }
        });
        let args = ["--play".to_owned(), "abc".to_owned()];
        assert!(matches!(
            claim(&dir, &args).unwrap(),
            Claim::Second { notified: true }
        ));

        let started = Instant::now();
        let (told, heard) = mpsc::channel();
        for _ in 0..2 {
            let told = told.clone();
            running
                .wait_for_second(move |second| {
                    told.send((args_of(second), started.elapsed())).unwrap();
                })
                .unwrap();
        }

        let (handed, _) = heard.recv().unwrap();
        assert_eq!(handed, args);
        let (handed, after) = heard.recv().unwrap();
        assert!(handed.is_empty());
        assert!(after >= ARGS_TIMEOUT, "given up after {after:?}");
        assert!(after < ARGS_TIMEOUT * 3, "given up after {after:?}");
        trickling.join().unwrap();
        drop(running);
    }

    #[test]
    fn a_question_is_answered_by_the_running_launcher() {
        let dir = Scratch::new("asked");
        let running = answering(first(&dir), |question| format!("heard {question}"));

        assert_eq!(ask(&dir, "Créé?", WITHIN, &WAITING).unwrap(), "heard Créé?");
        drop(running.join().unwrap());
    }

    #[test]
    fn a_question_without_the_token_is_refused_and_reaches_nobody() {
        let dir = Scratch::new("asked-stranger");
        let running = first(&dir);
        let serving = answering(running, |_| panic!("a stranger's question was heard"));
        fs::write(dir.join("launcher.token"), "guessed").unwrap();

        assert!(matches!(
            ask_once(&dir, "anything", WITHIN, &WAITING),
            Err(AskError::Refused)
        ));
        drop(serving.join().unwrap());
    }

    #[test]
    fn a_question_longer_than_the_launcher_reads_is_never_sent() {
        let dir = Scratch::new("asked-too-much");
        let running = first(&dir);
        let long = "a".repeat(usize::try_from(ARGS_MAX_BYTES).unwrap());

        assert!(matches!(
            ask(&dir, &long, WITHIN, &WAITING),
            Err(AskError::QuestionTooLong)
        ));

        let fits = "a".repeat(long.len() - 200);
        let serving = answering(running, |question| question.len().to_string());
        assert_eq!(
            ask(&dir, &fits, WITHIN, &WAITING).unwrap(),
            fits.len().to_string()
        );
        drop(serving.join().unwrap());
    }

    #[test]
    fn an_answer_longer_than_an_asker_reads_is_told_as_that() {
        let dir = Scratch::new("answered-too-much");
        let (told, heard) = mpsc::channel();
        let running = first(&dir);
        let serving = thread::spawn(move || {
            running
                .wait_for_second(move |second| {
                    if let Second::Asked(question) = second {
                        let long = "a".repeat(usize::try_from(ANSWER_MAX_BYTES).unwrap());
                        told.send(question.answer(long).is_err()).unwrap();
                    }
                })
                .unwrap();
            running
        });

        assert!(matches!(
            ask(&dir, "anything", WITHIN, &WAITING),
            Err(AskError::AnswerTooLong)
        ));
        assert!(heard.recv_timeout(WITHIN).unwrap());
        drop(serving.join().unwrap());
    }

    #[test]
    fn an_asker_that_gives_up_stops_waiting_and_the_launcher_sees_it_gone() {
        let dir = Scratch::new("asked-then-left");
        let running = first(&dir);
        let given_up = AtomicBool::new(false);
        let (told, heard) = mpsc::channel();
        let (left, gone) = mpsc::channel::<()>();
        let serving = thread::spawn(move || {
            running
                .wait_for_second(move |second| {
                    let Second::Asked(question) = second else {
                        return;
                    };
                    told.send(question.is_asker_waiting()).unwrap();
                    gone.recv_timeout(WITHIN).unwrap();
                    let seen_gone = (0..50).any(|_| {
                        thread::sleep(Duration::from_millis(20));
                        !question.is_asker_waiting()
                    });
                    told.send(seen_gone).unwrap();
                })
                .unwrap();
            running
        });

        thread::scope(|scope| {
            let asking = scope.spawn(|| ask(&dir, "anything", WITHIN, &given_up));
            assert!(heard.recv_timeout(WITHIN).unwrap());
            given_up.store(true, Ordering::Relaxed);
            assert!(matches!(asking.join().unwrap(), Err(AskError::GivenUp)));
        });
        left.send(()).unwrap();
        assert!(heard.recv_timeout(WITHIN).unwrap());
        drop(serving.join().unwrap());
    }

    #[test]
    fn an_asker_reads_past_what_it_was_sent_to_see_whether_it_waits() {
        let dir = Scratch::new("asked-and-checked");
        let running = first(&dir);
        let serving = thread::spawn(move || {
            running
                .wait_for_second(|second| {
                    if let Second::Asked(question) = second {
                        assert!(question.is_asker_waiting());
                        assert!(question.is_asker_waiting());
                        question.answer("still here".to_owned()).unwrap();
                    }
                })
                .unwrap();
            running
        });

        assert_eq!(
            ask(&dir, "anything", WITHIN, &WAITING).unwrap(),
            "still here"
        );
        drop(serving.join().unwrap());
    }

    #[test]
    fn a_question_has_no_answer_when_no_launcher_runs() {
        let dir = Scratch::new("asked-nobody");
        assert!(matches!(
            ask(&dir, "anything", WITHIN, &WAITING),
            Err(AskError::NotRunning)
        ));

        drop(first(&dir));
        assert!(matches!(
            ask(&dir, "anything", WITHIN, &WAITING),
            Err(AskError::NotRunning)
        ));
    }

    #[test]
    fn every_first_launcher_has_a_token_of_its_own() {
        let dir = Scratch::new("token");
        let before = first(&dir);
        let token = fs::read_to_string(dir.join("launcher.token")).unwrap();
        assert_eq!(token, before.token);
        assert_eq!(token.len(), 32);
        drop(before);
        let after = first(&dir);
        assert_ne!(after.token, token);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(dir.join("launcher.token"))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        drop(after);
    }

    #[test]
    fn second_launcher_reports_a_first_it_cannot_reach() {
        let dir = Scratch::new("unreachable");
        let running = first(&dir);
        fs::remove_file(dir.join("launcher.port")).unwrap();

        assert!(matches!(
            claim(&dir, &[]).unwrap(),
            Claim::Second { notified: false }
        ));
        drop(running);
    }

    #[test]
    fn launchers_of_two_folders_run_side_by_side() {
        let staging_dir = Scratch::new("folders-staging");
        let dev_dir = Scratch::new("folders-dev");
        let staging = first(&staging_dir);
        let dev = first(&dev_dir);
        drop((staging, dev));
    }

    #[test]
    fn lock_is_free_again_once_the_first_launcher_is_gone() {
        let dir = Scratch::new("restart");
        drop(first(&dir));
        drop(first(&dir));
    }
}
