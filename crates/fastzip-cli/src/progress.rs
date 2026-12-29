use std::io::{self, Write};
use std::time::{Duration, Instant};

use fastzip::{bytes_per_second, format_size, without_control_characters};
use terminal_size::terminal_size_of;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::text::format_duration;

const DELAY_BEFORE_FIRST_LINE: Duration = Duration::from_millis(300);
const DELAY_BEFORE_ESTIMATE: Duration = Duration::from_secs(1);
const SMALLEST_NAME_COLUMNS: usize = 12;
const PART_SEPARATOR: &str = "  ";
const OMISSION: &str = "…";

pub struct Status<'a> {
    pub done_bytes: u64,
    pub total_bytes: u64,
    pub elapsed: Duration,
    pub entry: &'a str,
}

impl Status<'_> {
    fn line(&self, columns: usize) -> String {
        let mut line = String::new();
        for part in self.parts() {
            let separator = if line.is_empty() { "" } else { PART_SEPARATOR };
            if line.width() + separator.len() + part.width() > columns {
                return line;
            }
            line += separator;
            line += &part;
        }
        let columns_for_name = columns.saturating_sub(line.width() + PART_SEPARATOR.len());
        if columns_for_name >= SMALLEST_NAME_COLUMNS {
            line += PART_SEPARATOR;
            line += &end_of_name(&without_control_characters(self.entry), columns_for_name);
        }
        line
    }

    fn parts(&self) -> impl Iterator<Item = String> {
        let percent = (u128::from(self.done_bytes) * 100)
            .checked_div(self.total_bytes.into())
            .unwrap_or(100);
        let done = format_size(self.done_bytes);
        let total = format_size(self.total_bytes);
        let speed = bytes_per_second(self.done_bytes, self.elapsed);
        let time_left = self
            .total_bytes
            .saturating_sub(self.done_bytes)
            .checked_div(speed)
            .map(|seconds| seconds.max(1))
            .filter(|_| self.elapsed >= DELAY_BEFORE_ESTIMATE)
            .map(|seconds| format!("{} left", format_duration(Duration::from_secs(seconds))));
        [
            Some(format!("{percent:3}%")),
            Some(format!("{done} / {total}")),
            Some(format!("{}/s", format_size(speed))),
            time_left,
        ]
        .into_iter()
        .flatten()
    }
}

fn end_of_name(name: &str, columns: usize) -> String {
    if name.width() <= columns {
        return name.to_owned();
    }
    let mut free_columns = columns - OMISSION.width();
    let start = name
        .char_indices()
        .rev()
        .take_while(|(_, character)| {
            let rest = free_columns.checked_sub(character.width().unwrap_or(0));
            free_columns = rest.unwrap_or(free_columns);
            rest.is_some()
        })
        .last()
        .map_or(name.len(), |(start, _)| start);
    format!("{OMISSION}{}", &name[start..])
}

pub struct ProgressLine {
    started: Instant,
    drawn_columns: usize,
}

impl ProgressLine {
    pub fn new() -> Self {
        Self {
            started: Instant::now(),
            drawn_columns: 0,
        }
    }

    pub fn restart(&mut self) {
        self.started = Instant::now();
    }

    pub fn is_worth_showing(&self) -> bool {
        self.started.elapsed() >= DELAY_BEFORE_FIRST_LINE
    }

    pub fn draw(&mut self, status: &Status<'_>) {
        let Some((terminal_size::Width(columns), _)) = terminal_size_of(io::stderr()) else {
            return;
        };
        let columns_without_wrapping = usize::from(columns).saturating_sub(1);
        let line = status.line(columns_without_wrapping);
        let width = line.width();
        let leftover = self.drawn_columns.min(columns_without_wrapping);
        let padding = leftover.saturating_sub(width);
        let _ = write!(io::stderr().lock(), "\r{line}{:padding$}", "");
        self.drawn_columns = width;
    }

    pub fn clear(&mut self) {
        let columns = std::mem::take(&mut self.drawn_columns);
        if columns > 0 {
            let _ = write!(io::stderr().lock(), "\r{:columns$}\r", "");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(entry: &str) -> Status<'_> {
        Status {
            done_bytes: 302_000_000,
            total_bytes: 720_000_000,
            elapsed: Duration::from_secs(2),
            entry,
        }
    }

    #[test]
    fn a_wide_terminal_shows_everything() {
        assert_eq!(
            status("photos/a.jpg").line(100),
            " 41%  302.0 MB / 720.0 MB  151.0 MB/s  2 s left  photos/a.jpg"
        );
    }

    #[test]
    fn the_line_never_exceeds_the_terminal() {
        let long_names = ["a/long/path/".repeat(20), "漢字".repeat(60)];
        for name in &long_names {
            for columns in 0..200 {
                let line = status(name).line(columns);
                assert!(line.width() <= columns, "{columns}: {line}");
            }
        }
    }

    #[test]
    fn a_long_name_keeps_its_end() {
        assert_eq!(end_of_name("photos/2026/summer.jpg", 12), "…/summer.jpg");
        assert_eq!(end_of_name("漢字漢字.txt", 9), "…漢字.txt");
        assert_eq!(end_of_name("漢字漢字.txt", 8), "…字.txt");
    }
}
