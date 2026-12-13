use std::{cmp::Reverse, fs, io, path::Path};

use launcher_core::files::blocking;
use launcher_install::Instance;

use crate::{
    log_lines::{self, LinesAsked, LogFile, LogLines},
    mask::Mask,
};

const REPORTS_DIR: &str = "crash-reports";
const REPORT_SUFFIX: &str = ".txt";
const JAVA_REPORT_PREFIX: &str = "hs_err_pid";
const JAVA_REPORT_SUFFIX: &str = ".log";

/// A crash report the game left in an instance: one Minecraft wrote, or one Java wrote when it crashed itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrashReport {
    /// The name of its file, which no other report of the instance has.
    pub name: String,
    pub file: LogFile,
}

/// The crash reports the game left in this instance, the newest first.
pub async fn crash_reports(instance: &Instance) -> io::Result<Vec<CrashReport>> {
    let folder = instance.folder().to_owned();
    blocking(|lost| lost, move || Ok(found_in(&folder))).await
}

/// Lines of the crash report of this name, as `crash_reports` lists it, masked. `None` when the instance has no report of the name.
pub async fn crash_report_lines(
    instance: &Instance,
    name: &str,
    asked: LinesAsked,
    mask: &Mask,
) -> io::Result<Option<LogLines>> {
    let folder = instance.folder().to_owned();
    let name = name.to_owned();
    let mask = mask.clone();
    let read = move || {
        let found = found_in(&folder)
            .into_iter()
            .find(|report| report.name == name);
        match found {
            Some(report) => log_lines::read(&report.file.path, &asked, &mask).map(Some),
            None => Ok(None),
        }
    };
    blocking(|lost| lost, read).await
}

fn found_in(folder: &Path) -> Vec<CrashReport> {
    let minecraft =
        files(&folder.join(REPORTS_DIR)).filter(|report| report.name.ends_with(REPORT_SUFFIX));
    let java = files(folder).filter(|report| {
        report.name.starts_with(JAVA_REPORT_PREFIX) && report.name.ends_with(JAVA_REPORT_SUFFIX)
    });
    let mut found: Vec<_> = minecraft.chain(java).collect();
    found.sort_by_key(|report| (Reverse(report.file.written), Reverse(report.name.clone())));
    found
}

fn files(folder: &Path) -> impl Iterator<Item = CrashReport> {
    fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let metadata = entry.metadata().ok()?;
            let name = entry.file_name().into_string().ok()?;
            metadata.is_file().then(|| CrashReport {
                name,
                file: LogFile::with(entry.path(), &metadata),
            })
        })
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, SystemTime};

    use launcher_testing::Scratch;

    use super::*;
    use crate::{log_lines::LinesFrom, testing::instance_in};

    fn written(path: &Path, text: &str, seconds_ago: u64) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
        let at = SystemTime::now() - Duration::from_secs(seconds_ago);
        fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(at)
            .unwrap();
    }

    fn first_lines() -> LinesAsked {
        LinesAsked {
            from: LinesFrom::Start,
            most: 200,
            containing: None,
        }
    }

    #[tokio::test]
    async fn the_reports_of_minecraft_and_of_java_are_listed_the_newest_first() {
        let dir = Scratch::new("crash-reports");
        let instance = instance_in(&dir).await;
        assert_eq!(crash_reports(&instance).await.unwrap(), []);

        let folder = instance.folder();
        let reports = folder.join(REPORTS_DIR);
        written(
            &reports.join("crash-2026-11-25_01.36.11-client.txt"),
            "a",
            300,
        );
        written(
            &reports.join("crash-2026-11-25_01.36.13-client.txt"),
            "b",
            200,
        );
        written(&reports.join("notes.md"), "not a report", 10);
        written(&folder.join("hs_err_pid4242.log"), "java", 100);
        written(&folder.join("options.txt"), "not a report", 10);
        fs::create_dir_all(reports.join("older.txt")).unwrap();

        let names: Vec<String> = crash_reports(&instance)
            .await
            .unwrap()
            .into_iter()
            .map(|report| report.name)
            .collect();
        assert_eq!(
            names,
            [
                "hs_err_pid4242.log",
                "crash-2026-11-25_01.36.13-client.txt",
                "crash-2026-11-25_01.36.11-client.txt",
            ]
        );
    }

    #[tokio::test]
    async fn a_report_is_read_by_its_name_and_never_by_a_path() {
        let dir = Scratch::new("crash-report-read");
        let instance = instance_in(&dir).await;
        let mask = Mask::of(Vec::new());
        let reports = instance.folder().join(REPORTS_DIR);
        written(&reports.join("crash-1-client.txt"), "first\nreport", 300);
        written(&reports.join("crash-2-client.txt"), "second", 200);
        written(&instance.folder().join("options.txt"), "the player's", 10);

        let newest = crash_reports(&instance).await.unwrap().remove(0);
        assert_eq!(newest.name, "crash-2-client.txt");
        assert_eq!(newest.file.path, reports.join("crash-2-client.txt"));
        assert_eq!(newest.file.bytes, 6);

        let lines = crash_report_lines(&instance, "crash-1-client.txt", first_lines(), &mask)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(lines.text, "first\nreport");
        assert_eq!(lines.span, Some((1, 2)));

        for no_report in [
            "../options.txt",
            "options.txt",
            "crash-reports/crash-1-client.txt",
        ] {
            let read = crash_report_lines(&instance, no_report, first_lines(), &mask).await;
            assert_eq!(read.unwrap(), None, "{no_report}");
        }
    }
}
