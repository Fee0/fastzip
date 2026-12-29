use std::borrow::Cow;
use std::fmt::Display;
use std::time::Duration;

const BYTES_PER_UNIT_STEP: f64 = 1000.0;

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

pub fn bytes_per_second(bytes: u64, elapsed: Duration) -> u64 {
    (bytes as f64 / elapsed.as_secs_f64().max(f64::EPSILON)) as u64
}

pub fn table_row(
    size: impl Display,
    compressed: impl Display,
    modified: impl Display,
    name: impl Display,
) -> String {
    format!("{size:>14} {compressed:>14}  {modified:16}  {name}")
}

pub fn parse_size(text: &str) -> Result<u64, String> {
    let digits_end = text
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(text.len());
    let (number, unit) = text.split_at(digits_end);
    let binary_shift = match unit.to_ascii_lowercase().as_str() {
        "" | "b" => 0,
        "k" => 10,
        "m" => 20,
        "g" => 30,
        "t" => 40,
        _ => return Err("use a number with an optional k, m, g or t".to_owned()),
    };
    number
        .parse::<u64>()
        .ok()
        .and_then(|number| number.checked_mul(1 << binary_shift))
        .ok_or_else(|| "this is not a valid size".to_owned())
}

pub fn without_control_characters(text: &str) -> Cow<'_, str> {
    if text.contains(char::is_control) {
        text.replace(char::is_control, "\u{FFFD}").into()
    } else {
        text.into()
    }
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
    fn sizes_take_binary_units() {
        assert_eq!(parse_size("12"), Ok(12));
        assert_eq!(parse_size("2G"), Ok(2 << 30));
        for invalid in ["", "k", "5x", "-1", "99999999999t"] {
            assert!(parse_size(invalid).is_err(), "{invalid}");
        }
    }

    #[test]
    fn names_cannot_control_the_terminal() {
        assert_eq!(without_control_characters("a\u{1b}[2Jb"), "a\u{FFFD}[2Jb");
    }
}
