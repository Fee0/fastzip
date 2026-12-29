use std::fmt::Display;
use std::io::{self, BufWriter, IsTerminal, Write};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use fastzip::{Entry, Event, bytes_per_second, format_size, without_control_characters};
use jiff::tz::TimeZone;
use jiff::{Timestamp, ZonedDateTime};
use serde::Serialize;

use crate::failure::{Failure, FailureKind};
use crate::text::table_row;

const PROGRESS_INTERVAL: Duration = Duration::from_millis(100);
const LONGEST_SHOWN_ENTRY: usize = 40;
const PROTOCOL_VERSION: u32 = 1;
const CLEAR_LINE: &str = "\r\x1b[2K";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutputFormat {
    Text,
    Json,
}

#[derive(Serialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
enum Message<'a> {
    Start {
        total_bytes: u64,
    },
    Progress {
        bytes: u64,
        total_bytes: u64,
        entry: &'a str,
        bytes_per_second: u64,
    },
    Entry {
        name: &'a str,
        size: u64,
        compressed_size: u64,
        modified: Option<String>,
        encrypted: bool,
    },
    Warning {
        message: &'a str,
    },
    Error {
        code: FailureKind,
        message: String,
    },
    Done {
        elapsed_ms: u64,
        #[serde(flatten)]
        totals: Totals,
    },
}

#[derive(Serialize)]
struct Line<'a> {
    v: u32,
    #[serde(flatten)]
    message: Message<'a>,
}

#[derive(Clone, Copy, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Totals {
    pub files: u64,
    pub directories: u64,
    pub symlinks: u64,
    pub skipped_existing: u64,
    pub content_bytes: u64,
    pub archive_bytes: u64,
}

struct ProgressState {
    started: Instant,
    total_bytes: u64,
    last_shown: Option<Instant>,
    is_line_visible: bool,
}

pub struct Reporter {
    format: OutputFormat,
    shows_progress_line: bool,
    progress: Mutex<ProgressState>,
    output_failure: OnceLock<io::Error>,
}

impl Reporter {
    pub fn new(format: OutputFormat) -> Self {
        Self {
            format,
            shows_progress_line: format == OutputFormat::Text && io::stderr().is_terminal(),
            progress: Mutex::new(ProgressState {
                started: Instant::now(),
                total_bytes: 0,
                last_shown: None,
                is_line_visible: false,
            }),
            output_failure: OnceLock::new(),
        }
    }

    fn progress_state(&self) -> MutexGuard<'_, ProgressState> {
        self.progress
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn json(&self, message: Message<'_>) {
        self.print(&json_line(message));
    }

    fn print(&self, line: &str) {
        self.print_all([line]);
    }

    fn print_all(&self, lines: impl IntoIterator<Item = impl Display>) {
        if self.output_failure.get().is_some() {
            return;
        }
        self.clear_progress_line();
        let mut output = BufWriter::new(io::stdout().lock());
        let written = lines
            .into_iter()
            .try_for_each(|line| writeln!(output, "{line}"))
            .and_then(|()| output.flush());
        if let Err(error) = written {
            drop(output.into_parts());
            let _ = self.output_failure.set(error);
        }
    }

    pub fn refuse_incomplete_output(&self) -> Result<(), Failure> {
        match self.output_failure.get() {
            Some(error) if error.kind() != io::ErrorKind::BrokenPipe => Err(Failure::output(error)),
            _ => Ok(()),
        }
    }

    fn print_error(&self, line: &str) {
        self.clear_progress_line();
        let _ = writeln!(io::stderr().lock(), "{line}");
    }

    fn clear_progress_line(&self) {
        let mut state = self.progress_state();
        if std::mem::take(&mut state.is_line_visible) {
            let _ = write!(io::stderr().lock(), "{CLEAR_LINE}");
        }
    }

    pub fn event(&self, event: Event<'_>) {
        match event {
            Event::Started { total_bytes } => {
                let mut state = self.progress_state();
                state.started = Instant::now();
                state.total_bytes = total_bytes;
                drop(state);
                if self.format == OutputFormat::Json {
                    self.json(Message::Start { total_bytes });
                }
            }
            Event::Advanced { done_bytes, entry } => self.advanced(done_bytes, entry),
            _ => {}
        }
    }

    fn advanced(&self, bytes: u64, entry: &str) {
        if self.format == OutputFormat::Text && !self.shows_progress_line {
            return;
        }
        let Ok(mut state) = self.progress.try_lock() else {
            return;
        };
        let is_too_early = state
            .last_shown
            .is_some_and(|last| last.elapsed() < PROGRESS_INTERVAL);
        if is_too_early {
            return;
        }
        state.last_shown = Some(Instant::now());
        state.is_line_visible = self.shows_progress_line;
        let total_bytes = state.total_bytes;
        let bytes_per_second = bytes_per_second(bytes, state.started.elapsed());
        if self.format == OutputFormat::Text {
            let percent = (bytes * 100).checked_div(total_bytes).unwrap_or(100);
            let name: String = without_control_characters(entry)
                .chars()
                .take(LONGEST_SHOWN_ENTRY)
                .collect();
            let speed = format_size(bytes_per_second);
            let _ = write!(
                io::stderr().lock(),
                "{CLEAR_LINE}{percent:3} %  {speed}/s  {name}"
            );
            return;
        }
        drop(state);
        self.json(Message::Progress {
            bytes,
            total_bytes,
            entry,
            bytes_per_second,
        });
    }

    pub fn list(&self, entries: &[Entry], total_bytes: u64) {
        let (first_line, entry_line): (_, fn(&Entry) -> String) = match self.format {
            OutputFormat::Json => (json_line(Message::Start { total_bytes }), entry_as_json),
            OutputFormat::Text => (
                table_row("size", "compressed", "modified", "name"),
                entry_as_table_row,
            ),
        };
        self.print_all(std::iter::once(first_line).chain(entries.iter().map(entry_line)));
    }

    pub fn warning(&self, message: &str) {
        match self.format {
            OutputFormat::Json => self.json(Message::Warning { message }),
            OutputFormat::Text => {
                self.print_error(&format!("warning: {}", without_control_characters(message)))
            }
        }
    }

    pub fn failure(&self, failure: &Failure) {
        if self.format == OutputFormat::Json {
            self.json(Message::Error {
                code: failure.kind,
                message: failure.to_string(),
            });
        }
        if self.format == OutputFormat::Text || self.output_failure.get().is_some() {
            self.print_error(&format!(
                "error: {}",
                without_control_characters(&failure.to_string())
            ));
        }
    }

    pub fn done(&self, summary: &str, elapsed: Duration, totals: Totals) {
        match self.format {
            OutputFormat::Json => self.json(Message::Done {
                elapsed_ms: elapsed.as_millis() as u64,
                totals,
            }),
            OutputFormat::Text => self.print(&without_control_characters(summary)),
        }
    }
}

fn json_line(message: Message<'_>) -> String {
    let line = Line {
        v: PROTOCOL_VERSION,
        message,
    };
    serde_json::to_string(&line).expect("messages have only text keys")
}

fn local_time(entry: &Entry) -> Option<ZonedDateTime> {
    let modified = Timestamp::try_from(entry.modified()?).ok()?;
    Some(modified.to_zoned_datetime(TimeZone::system()))
}

fn entry_as_json(entry: &Entry) -> String {
    json_line(Message::Entry {
        name: entry.name(),
        size: entry.size(),
        compressed_size: entry.compressed_size(),
        modified: local_time(entry).map(|time| {
            time.timestamp()
                .display_with_offset(time.offset())
                .to_string()
        }),
        encrypted: entry.is_encrypted(),
    })
}

fn entry_as_table_row(entry: &Entry) -> String {
    table_row(
        entry.size(),
        entry.compressed_size(),
        local_time(entry).map_or_else(String::new, |time| {
            time.strftime("%Y-%m-%d %H:%M").to_string()
        }),
        without_control_characters(entry.name()),
    )
}
