//! Dates on a FAT partition: local time in 2-second steps, 1980 to 2107.

use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use fatfs::{Date, DateTime, Time, TimeProvider};

const FIRST: DateTime =
    DateTime { date: Date { year: 1980, month: 1, day: 1 }, time: Time { hour: 0, min: 0, sec: 0, millis: 0 } };
const LAST: DateTime =
    DateTime { date: Date { year: 2107, month: 12, day: 31 }, time: Time { hour: 23, min: 59, sec: 58, millis: 0 } };

/// The FAT date of a Unix time, rounded down; the nearest FAT date when it
/// is out of range.
pub fn from_unix(secs: i64) -> DateTime {
    let secs = secs as libc::time_t;
    // SAFETY: tm is plain data, all zero is a valid value.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    // SAFETY: both pointers are valid for the call.
    if unsafe { libc::localtime_r(&secs, &mut tm) }.is_null() {
        return if secs < 0 { FIRST } else { LAST };
    }
    match tm.tm_year + 1900 {
        ..=1979 => FIRST,
        2108.. => LAST,
        year => DateTime {
            date: Date { year: year as u16, month: tm.tm_mon as u16 + 1, day: tm.tm_mday as u16 },
            time: Time {
                hour: tm.tm_hour as u16,
                min: tm.tm_min as u16,
                sec: tm.tm_sec.min(59) as u16 & !1,
                millis: 0,
            },
        },
    }
}

/// The Unix time of a FAT date, 0 if it is no valid date (other systems
/// leave the field empty).
pub fn to_unix(date: DateTime) -> i64 {
    // The hour skipped in spring does not exist: take the one after it.
    [0, 1]
        .into_iter()
        .map(|skip| {
            // SAFETY: tm is plain data, all zero is a valid value.
            let mut tm: libc::tm = unsafe { std::mem::zeroed() };
            tm.tm_year = date.date.year as i32 - 1900;
            tm.tm_mon = date.date.month as i32 - 1;
            tm.tm_mday = date.date.day as i32;
            tm.tm_hour = date.time.hour as i32 + skip;
            tm.tm_min = date.time.min as i32;
            tm.tm_sec = date.time.sec as i32;
            tm.tm_isdst = -1;
            if tm.tm_mon < 0 || tm.tm_mday == 0 {
                return 0;
            }
            // SAFETY: the pointer is valid for the call.
            unsafe { libc::mktime(&mut tm) as i64 }
        })
        .find(|secs| *secs != -1)
        .unwrap_or(0)
}

pub fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// Gives new and written files the current time.
#[derive(Debug)]
pub struct Clock;

/// The last date given, with its Unix second. The crate asks after every
/// write, and `localtime_r` reads the `/etc/localtime` link each time: a
/// request to the root filesystem, which made small writes slow (#1426).
static TODAY: Mutex<Option<(i64, DateTime)>> = Mutex::new(None);

impl TimeProvider for Clock {
    fn get_current_date(&self) -> Date {
        self.get_current_date_time().date
    }

    fn get_current_date_time(&self) -> DateTime {
        let secs = now();
        let mut last = TODAY.lock().unwrap_or_else(|err| err.into_inner());
        match *last {
            Some((at, date)) if at == secs => date,
            _ => {
                let date = from_unix(secs);
                *last = Some((secs, date));
                date
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_is_now() {
        let date = Clock.get_current_date_time();
        assert!((to_unix(date) - now()).abs() <= 2, "{date:?}");
        assert_eq!(Clock.get_current_date_time().date, date.date);
    }

    #[test]
    fn round_trip_and_limits() {
        // 2020-01-01 23:00, a leap day, summer time, the last second of a year
        for secs in [1577919600, 1582934400, 1751371201, 1798761599] {
            assert_eq!(to_unix(from_unix(secs)), secs & !1);
        }
        assert_eq!(from_unix(0), FIRST);
        assert_eq!(from_unix(-1_000_000_000), FIRST);
        assert_eq!(from_unix(5_000_000_000), LAST);
        assert_eq!(from_unix(i64::MAX), LAST);
        assert_eq!(from_unix(to_unix(FIRST)), FIRST);
        assert_eq!(from_unix(to_unix(LAST)), LAST);
        let empty = DateTime { date: Date { year: 1980, month: 0, day: 0 }, ..FIRST };
        assert_eq!(to_unix(empty), 0);
    }
}
