use std::borrow::Cow;
use std::path::{Display, Path};
use std::time::Duration;

const BYTES_PER_UNIT_STEP: f64 = 1000.0;

/// A readable size with decimal units, such as `1.5 MB`.
pub fn format_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= BYTES_PER_UNIT_STEP && unit + 1 < UNITS.len() {
        value /= BYTES_PER_UNIT_STEP;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

/// Replaces characters that control a terminal or change the direction of text, so that names from archives are safe to show.
pub fn without_control_characters(text: &str) -> Cow<'_, str> {
    if text.contains(is_deceptive) {
        text.replace(is_deceptive, "\u{FFFD}").into()
    } else {
        text.into()
    }
}

fn is_deceptive(character: char) -> bool {
    let reorders_text = matches!(character, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}');
    character.is_control() || reorders_text
}

pub(crate) fn shown(path: &Path) -> Display<'_> {
    match path.strip_prefix(".") {
        Ok(rest) if !rest.as_os_str().is_empty() && !looks_like_an_option(rest) => rest.display(),
        _ => path.display(),
    }
}

fn looks_like_an_option(path: &Path) -> bool {
    path.as_os_str().as_encoded_bytes().starts_with(b"-")
}

pub fn bytes_per_second(bytes: u64, elapsed: Duration) -> u64 {
    (bytes as f64 / elapsed.as_secs_f64().max(f64::EPSILON)) as u64
}

/// A readable speed, such as `1.5 MB/s`.
pub fn format_speed(bytes: u64, elapsed: Duration) -> String {
    format!("{}/s", format_size(bytes_per_second(bytes, elapsed)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_are_readable() {
        assert_eq!(format_size(999), "999 B");
        assert_eq!(format_size(1_500_000), "1.5 MB");
    }

    #[test]
    fn speeds_are_readable() {
        assert_eq!(format_speed(3_000_000, Duration::from_secs(2)), "1.5 MB/s");
    }

    #[test]
    fn names_cannot_control_the_terminal() {
        assert_eq!(without_control_characters("a\u{1b}[2Jb"), "a\u{FFFD}[2Jb");
    }

    #[test]
    fn names_cannot_hide_their_extension_by_changing_the_text_direction() {
        assert_eq!(
            without_control_characters("a\u{202E}gpj.exe"),
            "a\u{FFFD}gpj.exe"
        );
        let hebrew_with_direction_mark = "\u{5D0}\u{200F}.txt";
        assert_eq!(
            without_control_characters(hebrew_with_direction_mark),
            hebrew_with_direction_mark
        );
    }

    #[test]
    fn paths_are_shown_without_a_leading_dot() {
        let parts: std::path::PathBuf = [".", "a", "b"].iter().collect();
        let expected: std::path::PathBuf = ["a", "b"].iter().collect();
        assert_eq!(shown(&parts).to_string(), expected.display().to_string());
        assert_eq!(shown(Path::new(".")).to_string(), ".");
        assert_eq!(shown(Path::new("./-x")).to_string(), "./-x");
    }
}
