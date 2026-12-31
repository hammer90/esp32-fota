use std::{
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::Duration,
};

use anyhow::Result;
use esp32_sdcard::{MountedFat, SdCard, SdPins, SdmmcCard};
use esp_idf_hal::{peripherals::Peripherals, reset::restart};
use esp_idf_svc::sntp;
use esp_idf_sys::{
    esp, esp_ota_get_running_partition, esp_ota_get_state_partition,
    esp_ota_img_states_t_ESP_OTA_IMG_PENDING_VERIFY, esp_ota_mark_app_valid_cancel_rollback,
};
use log::info;
use server::server;
use wifi::wifi;

mod server;
mod wifi;

static STOP: AtomicBool = AtomicBool::new(false);

pub fn mark_ota_valid() {
    unsafe {
        let app_partition = esp_ota_get_running_partition();
        let mut ota_state = 0;
        let result = esp!(esp_ota_get_state_partition(app_partition, &mut ota_state));
        info!("get OTA state: {:?}", result);
        info!("OTA state for current partition: {}", ota_state);
        if result.is_err() || ota_state == esp_ota_img_states_t_ESP_OTA_IMG_PENDING_VERIFY {
            esp_ota_mark_app_valid_cancel_rollback();
            info!("Marked app as functional");
        } else {
            info!("Already marked as functional, skipping");
        }
    }
}

fn main() -> Result<()> {
    // It is necessary to call this function once. Otherwise some patches to the runtime
    // implemented by esp-idf-sys might not link properly. See https://github.com/esp-rs/esp-idf-template/issues/71
    esp_idf_svc::sys::link_patches();

    // Bind the log crate to the ESP Logging facilities
    esp_idf_svc::log::EspLogger::initialize_default();

    let peripherals = Peripherals::take()?;

    let pins = SdPins {
        cmd: peripherals.pins.gpio15,
        clk: peripherals.pins.gpio14,
        d0: peripherals.pins.gpio2,
        d1: peripherals.pins.gpio4,
        d2: peripherals.pins.gpio12,
        d3: peripherals.pins.gpio13,
    };

    let sd = SdmmcCard::new(pins)?;
    let size = sd.size();
    let read_block_len = sd.read_block_len();
    let sector_size = sd.sector_size();
    let sector_count = sd.sector_count();
    info!(
        "card size: {} MB, read block size: {}, sector size: {}, sector count: {}",
        size / (1024 * 1024),
        read_block_len,
        sector_size,
        sector_count,
    );
    let mounted = MountedFat::mount(sd, "/sd")?;
    let statistics = mounted.statistics();
    info!("{:?}", statistics);

    let _wifi = wifi(peripherals.modem)?;

    let _sntp = sntp::EspSntp::new_default()?;
    info!("SNTP initialized");

    let server = server(&STOP)?;

    for _ in 0..100 {
        if STOP.load(Ordering::Relaxed) {
            server.stop();
        }
        if server.is_stopped() {
            break;
        }
        thread::sleep(Duration::from_millis(100));
    }
    if !server.is_stopped() {
        // is the server is stable for 10s, mark ota as valid
        mark_ota_valid();
    }
    while !server.is_stopped() {
        if STOP.load(Ordering::Relaxed) {
            server.stop();
        }
        thread::sleep(Duration::from_millis(100));
    }

    drop(mounted);

    info!("restarting in 20 seconds");
    thread::sleep(Duration::from_secs(10));
    info!("restarting in 10 seconds");
    thread::sleep(Duration::from_secs(5));
    info!("restarting in 5 seconds");
    thread::sleep(Duration::from_secs(2));
    info!("restarting in 3 seconds");
    thread::sleep(Duration::from_secs(1));
    info!("restarting in 2 seconds");
    thread::sleep(Duration::from_secs(1));
    info!("restarting in 1 seconds");
    thread::sleep(Duration::from_secs(1));

    restart()
}
