use core::cell::Cell;

use chrono::{DateTime, Datelike, Timelike, Utc};
use embassy_time::Instant;
use embedded_fatfs::{Date, NullTimeProvider, Time, TimeProvider};

const YEARS_SUPPORTED_BY_FAT: core::ops::RangeInclusive<i32> = 1980..=2107;

/// Wall clock in UTC, provides the timestamps of the files on the SD card.
#[derive(Debug, Default)]
pub struct Clock {
    unix_seconds_at_boot: Cell<Option<u64>>,
}

impl Clock {
    pub fn synchronize(&self, unix_seconds: u64) {
        let at_boot = unix_seconds.saturating_sub(Instant::now().as_secs());
        self.unix_seconds_at_boot.set(Some(at_boot));
    }

    pub fn now(&self) -> Option<DateTime<Utc>> {
        let unix_seconds = self.unix_seconds_at_boot.get()? + Instant::now().as_secs();
        DateTime::from_timestamp(i64::try_from(unix_seconds).ok()?, 0)
    }
}

impl TimeProvider for Clock {
    fn get_current_date(&self) -> Date {
        self.get_current_date_time().date
    }

    fn get_current_date_time(&self) -> embedded_fatfs::DateTime {
        match self.now() {
            Some(now) if YEARS_SUPPORTED_BY_FAT.contains(&now.year()) => {
                embedded_fatfs::DateTime::new(
                    Date::new(now.year() as u16, now.month() as u16, now.day() as u16),
                    Time::new(
                        now.hour() as u16,
                        now.minute() as u16,
                        now.second() as u16,
                        0,
                    ),
                )
            }
            _ => NullTimeProvider::new().get_current_date_time(),
        }
    }
}
