#![no_std]
#![no_main]

mod ota_slot;
mod sd_host;

use embassy_futures::block_on;
use esp_backtrace as _;
use esp_hal::{clock::CpuClock, peripherals::SDHOST, system::software_reset};
use log::{error, info};
use no_std_loader::{
    sd_card::mount_first_fat32_partition,
    update::{FirmwareSlot, Outcome, boot_target_version},
};
use ota_slot::OtaSlot;
use sd_host::{BusyWaitDelay, SdPins};

esp_bootloader_esp_idf::esp_app_desc!();

#[esp_hal::main]
fn main() -> ! {
    let peripherals = esp_hal::init(esp_hal::Config::default().with_cpu_clock(CpuClock::max()));
    esp_println::logger::init_logger_from_env();

    info!("SdCard image loader (no_std)");
    info!("Version: {}", env!("VERGEN_GIT_SHA"));
    info!("Rust-Version: {}", env!("VERGEN_RUSTC_SEMVER"));

    let sd_pins = SdPins {
        cmd: peripherals.GPIO15,
        clk: peripherals.GPIO14,
        d0: peripherals.GPIO2,
        d1: peripherals.GPIO4,
        d2: peripherals.GPIO12,
        d3: peripherals.GPIO13,
    };

    match OtaSlot::new(peripherals.FLASH) {
        Ok(mut slot) => {
            match block_on(update_from_sd_card(peripherals.SDHOST, sd_pins, &mut slot)) {
                Some(outcome) => info!("{:?}", outcome),
                None => boot_flashed_image(&mut slot),
            }
        }
        Err(e) => error!("failed to find the OTA partition: {:?}", e),
    }

    info!("all done");
    software_reset()
}

async fn update_from_sd_card(
    sd_host: SDHOST<'_>,
    pins: SdPins<'_>,
    slot: &mut OtaSlot<'_>,
) -> Option<Outcome> {
    let controller = sd_host::new_controller(sd_host)
        .inspect_err(|e| error!("failed to configure the SD host: {:?}", e))
        .ok()?;
    let card = sd_host::open_card(&controller, pins)
        .await
        .inspect_err(|e| error!("failed to initialize the SD card: {:?}", e))
        .ok()?;
    let volume = mount_first_fat32_partition(card)
        .await
        .inspect_err(|e| error!("failed to mount the SD card: {:?}", e))
        .ok()?;
    boot_target_version(&volume, slot, &mut BusyWaitDelay)
        .await
        .inspect_err(|e| error!("failed to update: {:?}", e))
        .ok()
}

fn boot_flashed_image(slot: &mut OtaSlot<'_>) {
    if !slot.holds_bootable_image() {
        error!("the OTA partition does not contain a valid image");
        return;
    }
    info!("falling back to the already flashed image");
    if let Err(e) = slot.select_for_next_boot() {
        error!("failed to set boot partition: {:?}", e);
    }
}

#[unsafe(no_mangle)]
fn custom_halt() -> ! {
    software_reset()
}
