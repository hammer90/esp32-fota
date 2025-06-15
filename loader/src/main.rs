use std::{
    ffi::c_void,
    fs::{read_to_string, write, File, OpenOptions},
    io::{Read, Seek, SeekFrom},
};

use anyhow::{bail, Result};
use esp_idf_hal::{prelude::*, reset::restart};
use esp_idf_sys::{
    esp, esp_ota_begin, esp_ota_end, esp_ota_get_app_partition_count,
    esp_ota_get_next_update_partition, esp_ota_get_running_partition, esp_ota_get_state_partition,
    esp_ota_set_boot_partition, esp_ota_write, esp_partition_find_first, esp_partition_get_sha256,
    esp_partition_subtype_t_ESP_PARTITION_SUBTYPE_DATA_OTA, esp_partition_t,
    esp_partition_type_t_ESP_PARTITION_TYPE_DATA,
};
use log::{error, info, warn};
use sdcard::{MountedFat, SdPins, SdmmcCard};
use sha2::{Digest, Sha256};

mod sdcard;

fn get_ota_partition() -> Result<esp_partition_t> {
    unsafe {
        let count = esp_ota_get_app_partition_count();
        if count != 1 {
            error!("Unsupported number of OTA partitions: {} != 1", count);
            bail!("Unsupported number of OTA partitions: {} != 1", count);
        }
        info!("Number of OTA partitions: {}", count);
        let app_partition = esp_ota_get_running_partition();
        info!("Current partition: {:?}", *app_partition);
        let ota_data_partition = esp_partition_find_first(
            esp_partition_type_t_ESP_PARTITION_TYPE_DATA,
            esp_partition_subtype_t_ESP_PARTITION_SUBTYPE_DATA_OTA,
            std::ptr::null(),
        );
        info!("OTA data partition: {:?}", *ota_data_partition);
        let mut ota_state = 0;
        info!(
            "get OTA state: {:?}",
            esp!(esp_ota_get_state_partition(app_partition, &mut ota_state))
        );
        info!("OTA state: {}", ota_state);
        let partition = esp_ota_get_next_update_partition(std::ptr::null());
        Ok(*partition)
    }
}

fn verify_image(file: &mut File) -> Result<u64> {
    let len = file.metadata()?.len();

    const BLOCK_LEN: u64 = 4096;
    let mut buf = [0; BLOCK_LEN as usize];

    let app_len = len - 32; // last 256 bit of app image are the hash
    let mut hasher = Sha256::new();
    let count = app_len / BLOCK_LEN;
    let reminder = app_len % BLOCK_LEN;

    for _ in 0..count {
        file.read_exact(&mut buf)?;
        hasher.update(&buf);
    }

    let mut slice = &mut buf[0..reminder as usize];
    file.read_exact(&mut slice)?;
    hasher.update(&slice);

    let cal_hash = hasher.finalize();
    let mut actual_hash = [0; 32];
    file.read_exact(&mut actual_hash)?;

    file.seek(SeekFrom::Start(0))?;

    for i in 0..32 {
        if cal_hash[i] != actual_hash[i] {
            error!("hashes are different, {:?} != {:?}", cal_hash, actual_hash);
            bail!("corrupt image");
        }
    }

    Ok(len)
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
    info!(
        "card size: {} MB, read block size: {}",
        size / (1024 * 1024),
        read_block_len
    );
    let mounted = MountedFat::mount(sd, "/sd")?;
    let statistics = mounted.statistics();
    info!("{:?}", statistics);

    info!("SdCard image loader");
    info!("Version: {}", env!("VERGEN_GIT_SHA"));
    info!("Rust-Version: {}", env!("VERGEN_RUSTC_SEMVER"));

    let partition = get_ota_partition()?;
    info!("Found OTA partition: {:?}", partition);

    let current_version = read_to_string("/sd/firmware/current")?;
    let current_version = current_version.trim();
    info!("current version: {}", current_version);

    let target_version = read_to_string("/sd/firmware/target")?;
    let target_version = target_version.trim();
    info!("target version: {}", target_version);

    if current_version != target_version {
        info!("versions are different, updating...");

        let target_file_name = format!("/sd/firmware/versions/{}", target_version);
        info!("target firmware located in: {}", target_file_name);

        let mut image = OpenOptions::new().read(true).open(target_file_name)?;

        info!("Verifying image");
        let len = verify_image(&mut image)?;

        unsafe {
            let mut handle = 0;
            info!("Start flashing, image size: {}", len);
            esp!(esp_ota_begin(&partition, len as usize, &mut handle))?;
            const BLOCK_LEN: u64 = 4096;
            let mut buf = [0; BLOCK_LEN as usize];
            let count = len / BLOCK_LEN;
            let reminder = len % BLOCK_LEN;
            info!("Flashing with block size: {}", buf.len());
            for _ in 0..count {
                image.read_exact(&mut buf)?;
                esp!(esp_ota_write(
                    handle,
                    buf.as_ptr() as *const c_void,
                    BLOCK_LEN as usize
                ))?;
            }
            let mut slice = &mut buf[0..reminder as usize];
            image.read_exact(&mut slice)?;
            esp!(esp_ota_write(
                handle,
                buf.as_ptr() as *const c_void,
                reminder as usize
            ))?;
            info!("Finished flashing");
            esp!(esp_ota_end(handle))?;
            let mut sha = [0_u8; 32];
            let hash_result = esp!(esp_partition_get_sha256(&partition, sha.as_mut_ptr()));
            if let Err(e) = hash_result {
                warn!("Failed to validate partition: {}", e);
            }
            info!("Setting boot partition");
            esp!(esp_ota_set_boot_partition(&partition))?;
            info!("Updating current version");
            write("/sd/firmware/current", target_version)?;
        }
    } else {
        info!("versions are equal, nothing to do");
        info!("Setting boot partition");
        unsafe {
            esp!(esp_ota_set_boot_partition(&partition))?;
        }
    }
    info!("All done");

    drop(mounted);

    restart();
}
