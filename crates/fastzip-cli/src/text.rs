use std::fmt::Display;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_take_binary_units() {
        assert_eq!(parse_size("12"), Ok(12));
        assert_eq!(parse_size("2G"), Ok(2 << 30));
        for invalid in ["", "k", "5x", "-1", "99999999999t"] {
            assert!(parse_size(invalid).is_err(), "{invalid}");
        }
    }
}
