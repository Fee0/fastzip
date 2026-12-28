use std::io::{self, IsTerminal, Write};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use chrono::{DateTime, Local, SecondsFormat};
use fastzip_core::{Entry, Event};
use serde::Serialize;

use crate::failure::{Failure, FailureKind};
use crate::text::{format_size, without_control_characters};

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
        }
    }

    fn progress_state(&self) -> MutexGuard<'_, ProgressState> {
        self.progress
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn json(&self, message: Message<'_>) {
        let line = Line {
            v: PROTOCOL_VERSION,
            message,
        };
        if let Ok(text) = serde_json::to_string(&line) {
            self.print(&text);
        }
    }

    pub fn print(&self, line: &str) {
        self.clear_progress_line();
        let written = writeln!(io::stdout().lock(), "{line}");
        if written.is_err_and(|error| error.kind() == io::ErrorKind::BrokenPipe) {
            std::process::exit(0);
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
        let seconds = state.started.elapsed().as_secs_f64();
        let bytes_per_second = (bytes as f64 / seconds.max(f64::EPSILON)) as u64;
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

    pub fn list_started(&self, total_bytes: u64) {
        match self.format {
            OutputFormat::Json => self.json(Message::Start { total_bytes }),
            OutputFormat::Text => self.print(&format!(
                "{:>14} {:>14}  {:16}  name",
                "size", "compressed", "modified"
            )),
        }
    }

    pub fn entry(&self, entry: &Entry) {
        let modified = entry.modified().map(DateTime::<Local>::from);
        match self.format {
            OutputFormat::Json => self.json(Message::Entry {
                name: entry.name(),
                size: entry.size(),
                compressed_size: entry.compressed_size(),
                modified: modified.map(|time| time.to_rfc3339_opts(SecondsFormat::Secs, false)),
                encrypted: entry.is_encrypted(),
            }),
            OutputFormat::Text => self.print(&format!(
                "{:>14} {:>14}  {:16}  {}",
                entry.size(),
                entry.compressed_size(),
                modified.map_or_else(String::new, |time| time
                    .format("%Y-%m-%d %H:%M")
                    .to_string()),
                without_control_characters(entry.name())
            )),
        }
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
        match self.format {
            OutputFormat::Json => self.json(Message::Error {
                code: failure.kind,
                message: failure.to_string(),
            }),
            OutputFormat::Text => self.print_error(&format!(
                "error: {}",
                without_control_characters(&failure.to_string())
            )),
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
