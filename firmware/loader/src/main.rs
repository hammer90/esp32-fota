use std::{
    ffi::c_void,
    fs::{File, OpenOptions},
    io::Read,
    thread::sleep,
    time::Duration,
};

use anyhow::{bail, Result};
use esp32_sdcard::{MountedFat, SdCard, SdPins, SdmmcCard};
use esp_idf_hal::{peripherals::Peripherals, reset::restart};
use esp_idf_sys::{
    esp, esp_ota_begin, esp_ota_end, esp_ota_get_app_partition_count,
    esp_ota_get_next_update_partition, esp_ota_get_running_partition, esp_ota_get_state_partition,
    esp_ota_img_states_t_ESP_OTA_IMG_ABORTED, esp_ota_img_states_t_ESP_OTA_IMG_INVALID,
    esp_ota_img_states_t_ESP_OTA_IMG_NEW, esp_ota_img_states_t_ESP_OTA_IMG_PENDING_VERIFY,
    esp_ota_img_states_t_ESP_OTA_IMG_UNDEFINED, esp_ota_img_states_t_ESP_OTA_IMG_VALID,
    esp_ota_set_boot_partition, esp_ota_write, esp_partition_find_first, esp_partition_get_sha256,
    esp_partition_subtype_t_ESP_PARTITION_SUBTYPE_DATA_OTA, esp_partition_t,
    esp_partition_type_t_ESP_PARTITION_TYPE_DATA,
};
use fota_utils::{
    fota_filename, get_current_version, get_target_version, set_current_version, verify_image,
};
use log::{error, info, warn};

fn ota_state_to_string(ota_state: u32) -> &'static str {
    match ota_state {
        #[allow(non_upper_case_globals)]
        esp_ota_img_states_t_ESP_OTA_IMG_NEW => "new",
        #[allow(non_upper_case_globals)]
        esp_ota_img_states_t_ESP_OTA_IMG_PENDING_VERIFY => "pending",
        #[allow(non_upper_case_globals)]
        esp_ota_img_states_t_ESP_OTA_IMG_VALID => "valid",
        #[allow(non_upper_case_globals)]
        esp_ota_img_states_t_ESP_OTA_IMG_INVALID => "invalid",
        #[allow(non_upper_case_globals)]
        esp_ota_img_states_t_ESP_OTA_IMG_ABORTED => "aborted",
        #[allow(non_upper_case_globals)]
        esp_ota_img_states_t_ESP_OTA_IMG_UNDEFINED => "undefined",
        _ => "unknown",
    }
}

fn get_ota_partition() -> Result<(esp_partition_t, u32)> {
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
        info!(
            "OTA state of current partition: {} ({})",
            ota_state_to_string(ota_state),
            ota_state
        );

        let partition = esp_ota_get_next_update_partition(std::ptr::null());
        info!("OTA partition: {:?}", *partition);
        info!(
            "get OTA state: {:?}",
            esp!(esp_ota_get_state_partition(partition, &mut ota_state))
        );
        info!(
            "OTA state of OTA partition: {} ({})",
            ota_state_to_string(ota_state),
            ota_state
        );
        Ok((*partition, ota_state))
    }
}

struct State<'a> {
    mounted: MountedFat<SdmmcCard<'a>>,
    target_version: String,
    partition: esp_partition_t,
    image: File,
    len: u64,
}

fn non_critical_section<'a>() -> Result<Option<State<'a>>> {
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

    info!("SdCard image loader");
    info!("Version: {}", env!("VERGEN_GIT_SHA"));
    info!("Rust-Version: {}", env!("VERGEN_RUSTC_SEMVER"));

    let (partition, ota_state) = get_ota_partition()?;

    let current_version = get_current_version()?;
    info!("current version: {}", current_version);

    let target_version = get_target_version()?;
    info!("target version: {}", target_version);

    if current_version != target_version {
        info!("versions are different, updating...");

        let target_file_name = fota_filename(&target_version);
        info!("target firmware located in: {}", target_file_name);

        info!("Verifying image");
        verify_image(&target_version)?;

        let image = OpenOptions::new().read(true).open(target_file_name)?;
        let len = image.metadata()?.len();

        Ok(Some(State {
            mounted,
            target_version,
            partition,
            image,
            len,
        }))
    } else {
        info!("versions are equal, nothing to do");
        if ota_state == esp_ota_img_states_t_ESP_OTA_IMG_ABORTED {
            info!("no version update but last failed");
            info!("waiting 60s");
            sleep(Duration::from_secs(30));
            info!("waiting 30s");
            sleep(Duration::from_secs(20));
            info!("waiting 10s");
            sleep(Duration::from_secs(10));
        }
        info!("Setting boot partition");
        unsafe {
            esp!(esp_ota_set_boot_partition(&partition))?;
        }
        Ok(None)
    }
}

fn set_boot_partition() {
    unsafe {
        let partition = esp_ota_get_next_update_partition(std::ptr::null());
        if partition.is_null() {
            error!("Failed to find ota partition");
        }
        info!("Setting boot partition");
        if let Err(e) = esp!(esp_ota_set_boot_partition(partition)) {
            error!("Failed to set boot partition: {}", e);
        }
    }
}

fn critical_section(
    partition: esp_partition_t,
    target_version: String,
    mut image: File,
    len: u64,
) -> Result<()> {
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
        let slice = &mut buf[0..reminder as usize];
        image.read_exact(slice)?;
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
        set_current_version(&target_version)?;
    }
    Ok(())
}

fn main() -> Result<()> {
    // It is necessary to call this function once. Otherwise some patches to the runtime
    // implemented by esp-idf-sys might not link properly. See https://github.com/esp-rs/esp-idf-template/issues/71
    esp_idf_svc::sys::link_patches();

    // Bind the log crate to the ESP Logging facilities
    esp_idf_svc::log::EspLogger::initialize_default();

    let non_critical_result = non_critical_section();
    match non_critical_result {
        Err(e) => {
            error!("Failed to initialize: {}", e);
            set_boot_partition();
        }
        Ok(None) => (),
        Ok(Some(state)) => {
            let critical_result = critical_section(
                state.partition,
                state.target_version,
                state.image,
                state.len,
            );
            if let Err(e) = critical_result {
                error!("Failed to flash image, flash is in a broken state: {}", e);
            }
            drop(state.mounted);
        }
    }
    info!("All done");

    restart();
}
