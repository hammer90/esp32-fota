use std::fs::{exists, read_to_string};

use anyhow::Result;
use esp_idf_hal::prelude::*;
use log::info;
use sdcard::{MountedFat, SdPins, SdmmcCard};

mod sdcard;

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
    info!(
        "card size: {} MB, read block size: {}",
        size / (1024 * 1024),
        read_block_len
    );
    let mounted = MountedFat::mount(sd, "/sd")?;
    let statistics = mounted.statistics();
    info!("{:?}", statistics);

    log::info!("SdCard image loader");
    log::info!("Version: {}", env!("VERGEN_GIT_SHA"));
    log::info!("Rust-Version: {}", env!("VERGEN_RUSTC_SEMVER"));

    let current_version = read_to_string("/sd/firmware/current")?;
    let current_version = current_version.trim();
    log::info!("current version: {}", current_version);

    let target_version = read_to_string("/sd/firmware/target")?;
    let target_version = target_version.trim();
    log::info!("target version: {}", target_version);

    if current_version != target_version {
        log::info!("versions are different, updating...");
        let target_dir = format!("/sd/firmware/versions/{}", target_version);
        if !exists(&target_dir)? {
            log::info!("directory {} for version does not exist", target_dir);
        }
        let hash = read_to_string(format!("{}/hash", target_dir))?;
        let hash = hash.trim();
        log::info!("hash of new image: {}", hash);
    } else {
        log::info!("versions are equal, nothing to do");
    }

    Ok(())
}
