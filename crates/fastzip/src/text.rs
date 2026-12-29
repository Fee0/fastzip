use std::borrow::Cow;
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

/// Replaces control characters, so that names from archives are safe to print in a terminal.
pub fn without_control_characters(text: &str) -> Cow<'_, str> {
    if text.contains(char::is_control) {
        text.replace(char::is_control, "\u{FFFD}").into()
    } else {
        text.into()
    }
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
}
