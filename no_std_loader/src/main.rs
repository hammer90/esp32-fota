#![no_std]
#![no_main]

mod ota_slot;

use core::mem;

use embassy_futures::block_on;
use embedded_fatfs::NullTimeProvider;
use embedded_hal_async::delay::DelayNs;
use esp_backtrace as _;
use esp_hal::{clock::CpuClock, delay::Delay, peripherals::SDHOST, system::software_reset};
use log::{error, info};
use no_std_loader::update::{FirmwareSlot, Outcome, boot_target_version};
use no_std_sdcard::{
    esp32::{SdPins, new_controller, open_card},
    mount_first_fat32_partition,
};
use ota_slot::OtaSlot;

const RETRY_DELAY_SECONDS: u32 = 10;
const UART_FLUSH_MILLIS: u32 = 20;

esp_bootloader_esp_idf::esp_app_desc!();

#[esp_hal::main]
fn main() -> ! {
    let peripherals = esp_hal::init(esp_hal::Config::default().with_cpu_clock(CpuClock::max()));
    if let Err(e) = esp_idf_style_logger::init() {
        esp_println::println!("failed to initialize the logger: {}", e);
    }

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

    let is_image_selected = match OtaSlot::new(peripherals.FLASH) {
        Ok(mut slot) => {
            match block_on(update_from_sd_card(peripherals.SDHOST, sd_pins, &mut slot)) {
                Some(outcome) => {
                    info!("{:?}", outcome);
                    true
                }
                None => select_flashed_image(&mut slot),
            }
        }
        Err(e) => {
            error!("failed to find the OTA partition: {:?}", e);
            false
        }
    };

    if is_image_selected {
        info!("all done");
    } else {
        info!(
            "nothing to boot, check the SD card, next try in {}s",
            RETRY_DELAY_SECONDS
        );
        Delay::new().delay_millis(RETRY_DELAY_SECONDS * 1000);
    }
    restart()
}

struct BusyWaitDelay;

impl DelayNs for BusyWaitDelay {
    async fn delay_ns(&mut self, ns: u32) {
        embedded_hal::delay::DelayNs::delay_ns(&mut Delay::new(), ns);
    }
}

async fn update_from_sd_card(
    sd_host: SDHOST<'_>,
    pins: SdPins<'_>,
    slot: &mut OtaSlot<'_>,
) -> Option<Outcome> {
    let controller = new_controller(sd_host)
        .inspect_err(|e| error!("failed to configure the SD host: {:?}", e))
        .ok()?;
    let card = open_card(&controller, pins, BusyWaitDelay)
        .await
        .inspect_err(|e| error!("failed to initialize the SD card: {:?}", e))
        .ok()?;
    let volume = mount_first_fat32_partition(card, NullTimeProvider::new())
        .await
        .inspect_err(|e| error!("failed to mount the SD card: {:?}", e))
        .ok()?;
    let result = boot_target_version(&volume, slot, &mut BusyWaitDelay).await;
    // Dropping complains about a missing unmount if the card was already marked as dirty before
    mem::forget(volume);
    result
        .inspect_err(|e| error!("failed to update: {:?}", e))
        .ok()
}

fn select_flashed_image(slot: &mut OtaSlot<'_>) -> bool {
    if !slot.holds_bootable_image() {
        error!("the OTA partition does not contain a valid image");
        return false;
    }
    info!("falling back to the already flashed image");
    slot.select_for_next_boot()
        .inspect_err(|e| error!("failed to set boot partition: {:?}", e))
        .is_ok()
}

fn restart() -> ! {
    // A reset discards the log output which is still in the UART FIFO
    Delay::new().delay_millis(UART_FLUSH_MILLIS);
    software_reset()
}

#[unsafe(no_mangle)]
fn custom_halt() -> ! {
    restart()
}
