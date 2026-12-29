use std::time::{Duration, SystemTime, UNIX_EPOCH};

use chrono::{DateTime, Datelike, Local, LocalResult, NaiveDate, TimeZone, Timelike};

const FIRST_DOS_YEAR: i32 = 1980;
const LAST_DOS_YEAR: i32 = 2107;
const FIRST_DOS_MOMENT: u32 = 0x0021_0000;
const LAST_DOS_MOMENT: u32 = 0xFF9F_BF7D;
const AFTER_LAST_DOS_YEAR: Duration = Duration::from_secs(140 * 366 * 24 * 60 * 60);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Timestamp {
    pub(super) dos_local_time: u32,
    pub(super) unix_seconds: Option<i32>,
}

impl Timestamp {
    pub(crate) const UNKNOWN: Self = Self {
        dos_local_time: FIRST_DOS_MOMENT,
        unix_seconds: None,
    };

    pub(crate) fn from_system_time(time: SystemTime) -> Self {
        Self {
            dos_local_time: dos_from_local(&DateTime::from(within_supported_range(time))),
            unix_seconds: unix_seconds(time),
        }
    }

    pub(crate) fn to_system_time(self) -> Option<SystemTime> {
        match self.unix_seconds {
            Some(seconds) if seconds < 0 => {
                UNIX_EPOCH.checked_sub(Duration::from_secs(seconds.unsigned_abs().into()))
            }
            Some(seconds) => UNIX_EPOCH.checked_add(Duration::from_secs(seconds as u64)),
            None => local_from_dos(self.dos_local_time).map(SystemTime::from),
        }
    }
}

fn within_supported_range(time: SystemTime) -> SystemTime {
    time.clamp(UNIX_EPOCH, UNIX_EPOCH + AFTER_LAST_DOS_YEAR)
}

fn unix_seconds(time: SystemTime) -> Option<i32> {
    match time.duration_since(UNIX_EPOCH) {
        Ok(since) => i32::try_from(since.as_secs()).ok(),
        Err(before) => i32::try_from(before.duration().as_secs())
            .ok()
            .map(|seconds| -seconds),
    }
}

fn dos_from_local(time: &DateTime<Local>) -> u32 {
    if time.year() < FIRST_DOS_YEAR {
        return FIRST_DOS_MOMENT;
    }
    if time.year() > LAST_DOS_YEAR {
        return LAST_DOS_MOMENT;
    }
    let year = time.year() - FIRST_DOS_YEAR;
    let date = (year as u32) << 9 | time.month() << 5 | time.day();
    let clock = time.hour() << 11 | time.minute() << 5 | (time.second() / 2);
    date << 16 | clock
}

fn local_from_dos(dos: u32) -> Option<DateTime<Local>> {
    let (date, clock) = (dos >> 16, dos & 0xFFFF);
    let day = NaiveDate::from_ymd_opt(
        FIRST_DOS_YEAR + (date >> 9) as i32,
        date >> 5 & 0xF,
        date & 0x1F,
    )?;
    let moment = day.and_hms_opt(clock >> 11, clock >> 5 & 0x3F, (clock & 0x1F) * 2)?;
    match Local.from_local_datetime(&moment) {
        LocalResult::Single(time) | LocalResult::Ambiguous(time, _) => Some(time),
        LocalResult::None => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn moment(seconds: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(seconds)
    }

    #[test]
    fn unix_time_keeps_odd_seconds() {
        let time = moment(1_766_000_001);
        assert_eq!(
            Timestamp::from_system_time(time).to_system_time(),
            Some(time)
        );
    }

    #[test]
    fn dos_time_alone_survives_with_two_second_precision() {
        let dos_only = Timestamp {
            unix_seconds: None,
            ..Timestamp::from_system_time(moment(1_766_000_001))
        };
        assert_eq!(dos_only.to_system_time(), Some(moment(1_766_000_000)));
    }

    #[test]
    fn times_before_1980_become_the_first_dos_moment() {
        assert_eq!(
            Timestamp::from_system_time(UNIX_EPOCH).dos_local_time,
            FIRST_DOS_MOMENT
        );
    }

    #[test]
    fn times_after_2107_become_the_last_dos_moment() {
        let year_2200 = UNIX_EPOCH + Duration::from_secs(7_258_118_400);
        let times = [
            Some(year_2200),
            UNIX_EPOCH.checked_add(Duration::from_secs(1 << 53)),
        ];
        for time in times.into_iter().flatten() {
            let stored = Timestamp::from_system_time(time);
            assert_eq!(stored.dos_local_time, LAST_DOS_MOMENT);
            assert_eq!(stored.unix_seconds, None);
        }
    }

    #[test]
    fn impossible_dos_dates_are_unknown_instead_of_a_panic() {
        let invalid = Timestamp {
            dos_local_time: u32::MAX,
            unix_seconds: None,
        };
        assert_eq!(invalid.to_system_time(), None);
    }
}
