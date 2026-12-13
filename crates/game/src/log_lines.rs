use std::{
    fs::{File, Metadata},
    io::{self, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

use crate::mask::Mask;

const LONGEST_READ: u64 = 16 * 1024 * 1024;
/// How many letters the lines told of a log hold at most.
pub const LINES_MOST_LETTERS: usize = 40_000;

/// A log or a crash report as it lies on the disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogFile {
    pub path: PathBuf,
    pub bytes: u64,
    /// When it was last written, in seconds since 1970.
    pub written: Option<u64>,
}

impl LogFile {
    /// The file at `path`. Blocks.
    pub(crate) fn at(path: PathBuf) -> io::Result<Self> {
        let metadata = path.metadata()?;
        Ok(Self::with(path, &metadata))
    }

    pub(crate) fn with(path: PathBuf, metadata: &Metadata) -> Self {
        Self {
            path,
            bytes: metadata.len(),
            written: metadata
                .modified()
                .ok()
                .and_then(|at| at.duration_since(UNIX_EPOCH).ok())
                .map(|since| since.as_secs()),
        }
    }
}

/// Which lines of a log an asker wants.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinesAsked {
    pub from: LinesFrom,
    /// How many lines at most.
    pub most: usize,
    /// Only the lines that hold this text, whichever case its letters are in.
    pub containing: Option<String>,
}

/// Where the lines an asker wants begin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinesFrom {
    /// The first lines.
    Start,
    /// The last lines.
    End,
    /// This line, counted from 1, and the ones after it.
    Line(usize),
}

/// Lines of a log, masked, no longer than an answer to an AI client may be.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LogLines {
    /// How many lines the log has.
    pub lines_in_all: usize,
    /// The first and the last line told, counted from 1. None when no line is.
    pub span: Option<(usize, usize)>,
    /// The lines. One that was asked for by a text it holds comes after its number.
    pub text: String,
    /// How many lines hold the text asked for. None when none was.
    pub matching: Option<usize>,
    /// The one line told is longer than an answer may be and ends early.
    pub line_cut: bool,
    /// The log is longer than is read: its start is left out, and the lines count from where the read began.
    pub start_left_out: bool,
}

/// The lines asked for of the text file at `path`. Blocks.
pub(crate) fn read(path: &Path, asked: &LinesAsked, mask: &Mask) -> io::Result<LogLines> {
    let mut file = File::open(path)?;
    let start = file.metadata()?.len().saturating_sub(LONGEST_READ);
    file.seek(SeekFrom::Start(start))?;
    let mut bytes = Vec::new();
    file.take(LONGEST_READ).read_to_end(&mut bytes)?;
    let text = String::from_utf8_lossy(&bytes);
    let whole_lines = match start {
        0 => &*text,
        _ => text.split_once('\n').map_or("", |(_, rest)| rest),
    };
    Ok(LogLines {
        start_left_out: start > 0,
        ..picked(&mask.masked(whole_lines), asked, LINES_MOST_LETTERS)
    })
}

fn picked(text: &str, asked: &LinesAsked, most_letters: usize) -> LogLines {
    let lines: Vec<&str> = text.lines().collect();
    let lines_in_all = lines.len();
    let needle = asked.containing.as_ref().map(|text| text.to_lowercase());
    let mut wanted: Vec<(usize, &str)> = lines
        .into_iter()
        .enumerate()
        .map(|(at, line)| (at + 1, line))
        .filter(|(_, line)| {
            needle
                .as_ref()
                .is_none_or(|needle| line.to_lowercase().contains(needle))
        })
        .collect();
    let matching = needle.is_some().then_some(wanted.len());
    let from_the_end = asked.from == LinesFrom::End;
    match asked.from {
        LinesFrom::Start => {}
        LinesFrom::End => drop(wanted.drain(..wanted.len().saturating_sub(asked.most))),
        LinesFrom::Line(first) => wanted.retain(|(number, _)| *number >= first),
    }
    wanted.truncate(asked.most);

    if from_the_end {
        wanted.reverse();
    }
    let mut kept: Vec<String> = Vec::new();
    let mut letters = 0;
    let mut span: Option<(usize, usize)> = None;
    for (number, line) in wanted {
        let told = match needle {
            Some(_) => format!("{number}: {line}"),
            None => line.to_owned(),
        };
        let with_it = letters + told.chars().count() + usize::from(!kept.is_empty());
        if with_it > most_letters && !kept.is_empty() {
            break;
        }
        letters = with_it;
        kept.push(told);
        let (first, last) = span.unwrap_or((number, number));
        span = Some((first.min(number), last.max(number)));
    }
    if from_the_end {
        kept.reverse();
    }
    let mut text = kept.join("\n");
    let line_cut = letters > most_letters;
    if let Some((end, _)) = text.char_indices().nth(most_letters) {
        text.truncate(end);
    }
    LogLines {
        lines_in_all,
        span,
        text,
        matching,
        line_cut,
        ..LogLines::default()
    }
}

#[cfg(test)]
mod tests {
    use launcher_testing::Scratch;

    use super::*;

    fn asked(from: LinesFrom, most: usize) -> LinesAsked {
        LinesAsked {
            from,
            most,
            containing: None,
        }
    }

    fn holding(text: &str, from: LinesFrom, most: usize) -> LinesAsked {
        LinesAsked {
            containing: Some(text.to_owned()),
            ..asked(from, most)
        }
    }

    const LOG: &str = "one\ntwo ERROR\nthree\nfour error\nfive\n";

    #[test]
    fn the_lines_are_told_from_the_end_the_start_or_a_line_with_where_they_lie() {
        let last = picked(LOG, &asked(LinesFrom::End, 2), 1000);
        assert_eq!(last.text, "four error\nfive");
        assert_eq!(last.span, Some((4, 5)));
        assert_eq!(last.lines_in_all, 5);
        assert_eq!(last.matching, None);

        let first = picked(LOG, &asked(LinesFrom::Start, 2), 1000);
        assert_eq!(first.text, "one\ntwo ERROR");
        assert_eq!(first.span, Some((1, 2)));

        let middle = picked(LOG, &asked(LinesFrom::Line(3), 2), 1000);
        assert_eq!(middle.text, "three\nfour error");
        assert_eq!(middle.span, Some((3, 4)));

        let whole = picked(LOG, &asked(LinesFrom::End, 200), 1000);
        assert_eq!(whole.span, Some((1, 5)));

        let past = picked(LOG, &asked(LinesFrom::Line(9), 2), 1000);
        assert_eq!(past.text, "");
        assert_eq!(past.span, None);
        assert_eq!(past.lines_in_all, 5);
    }

    #[test]
    fn the_lines_that_hold_a_text_come_after_their_numbers_whichever_case_it_is_in() {
        let found = picked(LOG, &holding("Error", LinesFrom::End, 200), 1000);
        assert_eq!(found.text, "2: two ERROR\n4: four error");
        assert_eq!(found.span, Some((2, 4)));
        assert_eq!(found.matching, Some(2));

        let last = picked(LOG, &holding("error", LinesFrom::End, 1), 1000);
        assert_eq!(last.text, "4: four error");
        assert_eq!(last.matching, Some(2));

        let after = picked(LOG, &holding("error", LinesFrom::Line(3), 5), 1000);
        assert_eq!(after.text, "4: four error");

        let none = picked(LOG, &holding("warn", LinesFrom::End, 5), 1000);
        assert_eq!(none.text, "");
        assert_eq!(none.span, None);
        assert_eq!(none.matching, Some(0));
    }

    #[test]
    fn an_answer_that_would_be_too_long_keeps_whole_lines_next_to_where_it_was_asked_from() {
        let end = picked(LOG, &asked(LinesFrom::End, 200), 15);
        assert_eq!(end.text, "four error\nfive");
        assert_eq!(end.span, Some((4, 5)));
        assert!(!end.line_cut);

        let start = picked(LOG, &asked(LinesFrom::Start, 200), 15);
        assert_eq!(start.text, "one\ntwo ERROR");
        assert_eq!(start.span, Some((1, 2)));

        let tight = picked(LOG, &asked(LinesFrom::End, 200), 14);
        assert_eq!(tight.text, "five");
        assert_eq!(tight.span, Some((5, 5)));

        let cyrillic = picked("жжжж\nжжжж\nжжжж\n", &asked(LinesFrom::End, 200), 14);
        assert_eq!(cyrillic.span, Some((1, 3)));
        assert!(!cyrillic.line_cut);
    }

    #[test]
    fn a_line_longer_than_an_answer_is_told_alone_and_cut_to_the_letters_an_answer_holds() {
        let cut = picked("short\nžžžžžž\n", &asked(LinesFrom::End, 5), 5);

        assert_eq!(cut.text, "žžžžž");
        assert_eq!(cut.span, Some((2, 2)));
        assert!(cut.line_cut);
    }

    #[test]
    fn a_file_is_read_masked_and_is_known_by_its_size_and_when_it_was_written() {
        let dir = Scratch::new("log-lines");
        let log = dir.join("game.log");
        std::fs::write(&log, "started by Somebody\n--accessToken, secret, done\n").unwrap();
        let mask = Mask::of(vec!["somebody".to_owned()]);

        let lines = read(&log, &asked(LinesFrom::End, 200), &mask).unwrap();

        assert_eq!(
            lines.text,
            "started by ********\n--accessToken, ********, done"
        );
        assert_eq!(lines.span, Some((1, 2)));
        assert!(!lines.start_left_out);
        assert!(read(&dir.join("none.log"), &asked(LinesFrom::End, 1), &mask).is_err());

        let file = LogFile::at(log.clone()).unwrap();
        assert_eq!(file.path, log);
        assert_eq!(file.bytes, 48);
        assert!(file.written.is_some());
        assert!(LogFile::at(dir.join("none.log")).is_err());
    }
}
