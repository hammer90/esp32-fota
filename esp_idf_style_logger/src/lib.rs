#![no_std]

use esp_hal::time::Instant;
use esp_println::println;
use log::{Level, LevelFilter, Log, Metadata, Record, SetLoggerError};

const RED: &str = "\x1b[31m";
const GREEN: &str = "\x1b[32m";
const YELLOW: &str = "\x1b[33m";
const RESET: &str = "\x1b[0m";

struct EspIdfStyleLogger;

impl Log for EspIdfStyleLogger {
    fn enabled(&self, metadata: &Metadata) -> bool {
        metadata.level() <= log::max_level()
    }

    fn log(&self, record: &Record) {
        let (color, level) = match record.level() {
            Level::Error => (RED, 'E'),
            Level::Warn => (YELLOW, 'W'),
            Level::Info => (GREEN, 'I'),
            Level::Debug => (RESET, 'D'),
            Level::Trace => (RESET, 'V'),
        };
        let uptime = Instant::now().duration_since_epoch().as_millis();
        println!(
            "{}{} ({}) {}: {}{}",
            color,
            level,
            uptime,
            record.target(),
            record.args(),
            RESET
        );
    }

    fn flush(&self) {}
}

pub fn init() -> Result<(), SetLoggerError> {
    log::set_logger(&EspIdfStyleLogger)?;
    log::set_max_level(LevelFilter::Info);
    Ok(())
}
