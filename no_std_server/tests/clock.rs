use embedded_fatfs::TimeProvider;
use no_std_server::clock::Clock;

const NEW_YEAR_2027: u64 = 1_798_761_600;

#[test]
fn files_are_dated_1980_until_the_clock_is_synchronized() {
    let clock = Clock::default();

    let date = clock.get_current_date();

    assert!(clock.now().is_none());
    assert_eq!((date.year, date.month, date.day), (1980, 0, 0));
}

#[test]
fn synchronized_clock_dates_files() {
    let clock = Clock::default();

    clock.synchronize(NEW_YEAR_2027 + 12 * 3600 + 34 * 60);

    let now = clock.get_current_date_time();
    assert_eq!((now.date.year, now.date.month, now.date.day), (2027, 1, 1));
    assert_eq!((now.time.hour, now.time.min), (12, 34));
}

#[test]
fn time_not_supported_by_fat_is_ignored() {
    for unix_seconds in [0, 4_354_819_200, u64::MAX / 2] {
        let clock = Clock::default();

        clock.synchronize(unix_seconds);

        assert_eq!(clock.get_current_date().year, 1980);
    }
}
