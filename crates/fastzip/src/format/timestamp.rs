use std::time::{Duration, SystemTime, UNIX_EPOCH};

use jiff::civil::{Date, DateTime, Time};
use jiff::tz::TimeZone;

const FIRST_DOS_YEAR: i16 = 1980;
const LAST_DOS_YEAR: i16 = 2107;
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
            dos_local_time: local_from_system_time(within_supported_range(time))
                .map_or(FIRST_DOS_MOMENT, dos_from_local),
            unix_seconds: unix_seconds(time),
        }
    }

    pub(crate) fn to_system_time(self) -> Option<SystemTime> {
        match self.unix_seconds {
            Some(seconds) if seconds < 0 => {
                UNIX_EPOCH.checked_sub(Duration::from_secs(seconds.unsigned_abs().into()))
            }
            Some(seconds) => UNIX_EPOCH.checked_add(Duration::from_secs(seconds as u64)),
            None => local_from_dos(self.dos_local_time)
                .and_then(|time| system_time_from_local(time, TimeZone::system())),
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

fn local_from_system_time(time: SystemTime) -> Option<DateTime> {
    let moment = jiff::Timestamp::try_from(time).ok()?;
    Some(moment.to_zoned_datetime(TimeZone::system()).datetime())
}

fn system_time_from_local(time: DateTime, zone: TimeZone) -> Option<SystemTime> {
    let moment = time.to_zoned_datetime(zone).ok()?.timestamp();
    SystemTime::try_from(moment).ok()
}

fn dos_from_local(time: DateTime) -> u32 {
    if time.year() < FIRST_DOS_YEAR {
        return FIRST_DOS_MOMENT;
    }
    if time.year() > LAST_DOS_YEAR {
        return LAST_DOS_MOMENT;
    }
    let year = time.year() - FIRST_DOS_YEAR;
    let date = (year as u32) << 9 | (time.month() as u32) << 5 | time.day() as u32;
    let clock =
        (time.hour() as u32) << 11 | (time.minute() as u32) << 5 | (time.second() as u32 / 2);
    date << 16 | clock
}

fn local_from_dos(dos: u32) -> Option<DateTime> {
    let (date, clock) = (dos >> 16, dos & 0xFFFF);
    let day = Date::new(
        FIRST_DOS_YEAR + (date >> 9) as i16,
        (date >> 5 & 0xF) as i8,
        (date & 0x1F) as i8,
    )
    .ok()?;
    let clock = Time::new(
        (clock >> 11) as i8,
        (clock >> 5 & 0x3F) as i8,
        ((clock & 0x1F) * 2) as i8,
        0,
    )
    .ok()?;
    Some(day.to_datetime(clock))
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

    fn central_european_time(year: i16, month: i8, day: i8, hour: i8) -> Option<SystemTime> {
        let zone = TimeZone::posix("CET-1CEST,M3.5.0,M10.5.0/3").unwrap();
        system_time_from_local(Date::constant(year, month, day).at(hour, 30, 0, 0), zone)
    }

    #[test]
    fn a_local_time_that_occurs_twice_means_the_first_one() {
        let half_past_two_in_summer_time = moment(1_761_438_600);
        assert_eq!(
            central_european_time(2025, 10, 26, 2),
            Some(half_past_two_in_summer_time)
        );
    }

    #[test]
    fn a_local_time_skipped_by_the_clocks_moves_forward() {
        assert_eq!(
            central_european_time(2025, 3, 30, 2),
            central_european_time(2025, 3, 30, 3)
        );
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
