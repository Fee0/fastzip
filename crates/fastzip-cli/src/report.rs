use std::fmt::Display;
use std::io::{self, BufWriter, IsTerminal, Write};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use anstream::{AutoStream, ColorChoice};
use clap::builder::styling::{AnsiColor, Style};
use fastzip::{Entry, EntryKind, Event, bytes_per_second, without_control_characters};
use jiff::tz::TimeZone;
use jiff::{Timestamp, ZonedDateTime};
use serde::Serialize;

use crate::failure::{Failure, FailureKind};
use crate::progress::{ProgressLine, Status};
use crate::table::Table;

const PROGRESS_INTERVAL: Duration = Duration::from_millis(100);
const PROTOCOL_VERSION: u32 = 1;
const HEADER_STYLE: Style = Style::new().bold();
const ERROR_STYLE: Style = AnsiColor::Red.on_default().bold();
const WARNING_STYLE: Style = AnsiColor::Yellow.on_default().bold();
const TIP_STYLE: Style = AnsiColor::Green.on_default();

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutputFormat {
    Text,
    Json,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verbosity {
    Normal,
    Quiet,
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
        kind: &'static str,
        method: u16,
    },
    Damaged {
        name: &'a str,
    },
    Warning {
        code: &'static str,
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub compressed_bytes: Option<u64>,
}

struct ProgressState {
    started: Instant,
    total_bytes: u64,
    last_shown: Option<Instant>,
    line: ProgressLine,
}

pub struct Reporter {
    format: OutputFormat,
    shows_progress_line: bool,
    shows_summary: bool,
    styles_output: bool,
    styles_errors: bool,
    progress: Mutex<ProgressState>,
    output_failure: OnceLock<io::Error>,
}

impl Reporter {
    pub fn new(format: OutputFormat, verbosity: Verbosity) -> Self {
        let is_text = format == OutputFormat::Text;
        let is_normal = verbosity == Verbosity::Normal;
        Self {
            format,
            shows_progress_line: is_text && is_normal && io::stderr().is_terminal(),
            shows_summary: is_normal,
            styles_output: is_text && understands_styles(AutoStream::auto(io::stdout())),
            styles_errors: understands_styles(AutoStream::auto(io::stderr())),
            progress: Mutex::new(ProgressState {
                started: Instant::now(),
                total_bytes: 0,
                last_shown: None,
                line: ProgressLine::new(),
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

    pub fn clear_progress_line(&self) {
        self.progress_state().line.clear();
    }

    pub fn event(&self, event: Event<'_>) {
        match event {
            Event::Started { total_bytes } => {
                let mut state = self.progress_state();
                state.started = Instant::now();
                state.line.restart();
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
        if is_too_early || (self.shows_progress_line && !state.line.is_worth_showing()) {
            return;
        }
        state.last_shown = Some(Instant::now());
        let total_bytes = state.total_bytes;
        if self.format == OutputFormat::Text {
            let elapsed = state.started.elapsed();
            state.line.draw(&Status {
                done_bytes: bytes,
                total_bytes,
                elapsed,
                entry,
            });
            return;
        }
        let bytes_per_second = bytes_per_second(bytes, state.started.elapsed());
        drop(state);
        self.json(Message::Progress {
            bytes,
            total_bytes,
            entry,
            bytes_per_second,
        });
    }

    pub fn list(&self, entries: &[&Entry], elapsed: Duration, totals: Totals) {
        if self.format == OutputFormat::Json {
            let total_bytes = totals.content_bytes;
            let start = json_line(Message::Start { total_bytes });
            let lines = entries.iter().map(|entry| entry_as_json(entry));
            self.print_all(std::iter::once(start).chain(lines));
            self.done("", elapsed, totals);
            return;
        }
        let table = Table::fitting(&totals);
        let header = styled(&table.header(), HEADER_STYLE, self.styles_output);
        let rows = entries.iter().map(|entry| table.entry(entry));
        let lines = std::iter::once(header)
            .chain(rows)
            .chain(table.footer(&totals));
        self.print_all(lines);
    }

    pub fn warning(&self, code: &'static str, message: &str) {
        match self.format {
            OutputFormat::Json => self.json(Message::Warning { code, message }),
            OutputFormat::Text => self.print_labelled("warning", WARNING_STYLE, message),
        }
    }

    pub fn damaged(&self, name: &str, message: &str) {
        match self.format {
            OutputFormat::Json => self.json(Message::Damaged { name }),
            OutputFormat::Text => self.print_labelled("error", ERROR_STYLE, message),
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
            if failure.kind == FailureKind::Cancelled {
                self.print_error(&failure.to_string());
            } else {
                self.print_labelled("error", ERROR_STYLE, &failure.to_string());
            }
            if let Some(tip) = &failure.tip {
                self.print_labelled("  tip", TIP_STYLE, tip);
            }
        }
    }

    fn print_labelled(&self, label: &str, style: Style, message: &str) {
        let label = styled(&format!("{label}:"), style, self.styles_errors);
        self.print_error(&format!("{label} {}", without_control_characters(message)));
    }

    pub fn done(&self, summary: &str, elapsed: Duration, totals: Totals) {
        match self.format {
            OutputFormat::Json => self.json(Message::Done {
                elapsed_ms: elapsed.as_millis() as u64,
                totals,
            }),
            OutputFormat::Text if self.shows_summary => {
                self.print(&without_control_characters(summary));
            }
            OutputFormat::Text => {}
        }
    }
}

fn understands_styles<S: anstream::stream::RawStream>(stream: AutoStream<S>) -> bool {
    stream.current_choice() == ColorChoice::AlwaysAnsi
}

fn styled(text: &str, style: Style, is_styled: bool) -> String {
    if is_styled {
        format!("{style}{text}{style:#}")
    } else {
        text.to_owned()
    }
}

fn json_line(message: Message<'_>) -> String {
    let line = Line {
        v: PROTOCOL_VERSION,
        message,
    };
    serde_json::to_string(&line).expect("messages have only text keys")
}

pub fn local_time(entry: &Entry) -> Option<ZonedDateTime> {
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
        kind: match entry.kind() {
            EntryKind::File => "file",
            EntryKind::Directory => "directory",
            EntryKind::Symlink => "symlink",
            _ => "other",
        },
        method: entry.method().number(),
    })
}
