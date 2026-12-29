use std::fmt::Write;
use std::time::Duration;

use fastzip::format_speed;

const SMALLEST_SIZE_WITH_SPEED_BYTES: u64 = 1_000_000;

pub fn count(number: u64, singular: &str) -> String {
    let ending = if number == 1 { "" } else { "s" };
    format!("{number} {singular}{ending}")
}

pub fn percent_smaller(before: u64, after: u64) -> Option<u64> {
    let saved = u128::from(before.checked_sub(after)?);
    (saved * 100)
        .checked_div(before.into())
        .map(|percent| percent as u64)
}

pub fn format_duration(duration: Duration) -> String {
    const SECONDS_PER_MINUTE: u64 = 60;
    const MINUTES_PER_HOUR: u64 = 60;
    let milliseconds = (duration.as_secs_f64() * 1000.0).round();
    if duration.is_zero() {
        return "0 s".to_owned();
    }
    if milliseconds < 1000.0 {
        return format!("{} ms", milliseconds.max(1.0));
    }
    let seconds = duration.as_secs();
    if seconds >= SECONDS_PER_MINUTE {
        let minutes = seconds / SECONDS_PER_MINUTE;
        let (hours, minutes) = (minutes / MINUTES_PER_HOUR, minutes % MINUTES_PER_HOUR);
        return if hours > 0 {
            format!("{hours} h {minutes} min")
        } else {
            format!("{minutes} min {} s", seconds % SECONDS_PER_MINUTE)
        };
    }
    if duration.subsec_nanos() == 0 {
        format!("{seconds} s")
    } else {
        format!("{:.2} s", duration.as_secs_f64())
    }
}

pub fn time_and_speed(bytes: u64, elapsed: Duration) -> String {
    let mut text = format!("in {}", format_duration(elapsed));
    if bytes >= SMALLEST_SIZE_WITH_SPEED_BYTES {
        let _ = write!(text, ", {}", format_speed(bytes, elapsed));
    }
    text
}

pub fn parse_size(text: &str) -> Result<u64, String> {
    let digits_end = text
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(text.len());
    let (number, unit) = text.split_at(digits_end);
    let binary_shift = match unit.to_ascii_lowercase().as_str() {
        "" | "b" => 0,
        "k" | "kib" => 10,
        "m" | "mib" => 20,
        "g" | "gib" => 30,
        "t" | "tib" => 40,
        _ => return Err("use a number with an optional k, m, g or t, such as 500m".to_owned()),
    };
    number
        .parse::<u64>()
        .ok()
        .and_then(|number| number.checked_mul(1 << binary_shift))
        .ok_or_else(|| "this is not a valid size".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_take_binary_units() {
        assert_eq!(parse_size("12"), Ok(12));
        assert_eq!(parse_size("2G"), Ok(2 << 30));
        assert_eq!(parse_size("2GiB"), Ok(2 << 30));
        for invalid in ["", "k", "5x", "5MB", "-1", "99999999999t"] {
            assert!(parse_size(invalid).is_err(), "{invalid}");
        }
    }

    #[test]
    fn one_file_is_not_called_files() {
        assert_eq!(count(1, "file"), "1 file");
        assert_eq!(count(0, "file"), "0 files");
    }

    #[test]
    fn durations_use_a_fitting_unit() {
        for (milliseconds, expected) in [
            (0, "0 s"),
            (6, "6 ms"),
            (999, "999 ms"),
            (1000, "1 s"),
            (1234, "1.23 s"),
            (125_000, "2 min 5 s"),
            (7_500_000, "2 h 5 min"),
        ] {
            let duration = Duration::from_millis(milliseconds);
            assert_eq!(format_duration(duration), expected);
        }
        assert_eq!(format_duration(Duration::from_micros(999_900)), "1.00 s");
        assert_eq!(format_duration(Duration::from_micros(20)), "1 ms");
    }

    #[test]
    fn small_work_shows_no_speed() {
        let second = Duration::from_secs(1);
        assert_eq!(time_and_speed(999_999, second), "in 1 s");
        assert_eq!(time_and_speed(2_000_000, second), "in 1 s, 2.0 MB/s");
    }

    #[test]
    fn growth_is_not_shown_as_saving() {
        assert_eq!(percent_smaller(200, 50), Some(75));
        assert_eq!(percent_smaller(50, 200), None);
        assert_eq!(percent_smaller(0, 0), None);
    }
}
