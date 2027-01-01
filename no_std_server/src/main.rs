#![no_std]
#![no_main]
// The nested types of the router exceed the default limit
#![recursion_limit = "256"]

extern crate alloc;

mod sntp;
mod wifi;

use alloc::vec;
use core::fmt::Debug;

use block_device_driver::BlockDevice;
use embassy_executor::Spawner;
use embassy_futures::{
    join::{join, join_array},
    select::select,
};
use embassy_net::Stack;
use embassy_time::{Delay, Duration, Timer};
use embedded_fatfs::TimeProvider;
use embedded_storage::nor_flash::NorFlash;
use esp_backtrace as _;
use esp_bootloader_esp_idf::partitions::{
    DataPartitionSubType, PARTITION_TABLE_MAX_LEN, PartitionType, read_partition_table,
};
use esp_hal::{
    clock::CpuClock,
    delay::Delay as BlockingDelay,
    peripherals::{FLASH, Peripherals},
    ram,
    system::software_reset,
    timer::timg::TimerGroup,
};
use esp_storage::FlashStorage;
use fota_utils::ota_data::OTA_DATA_LEN;
use log::{error, info};
use no_std_sdcard::{
    BLOCK_LEN,
    esp32::{SdPins, new_controller, open_card},
    mount_first_fat32_partition,
};
use no_std_server::{
    api::{Api, MAX_CONNECTIONS},
    clock::Clock,
    wifi_config::load_wifi_config,
};
use picoserve::{Config, Server, Timeouts, routing::PathRouter};

const HTTP_PORT: u16 = 80;
const TCP_RX_BUFFER_LEN: usize = 8192;
const TCP_TX_BUFFER_LEN: usize = 2048;
const HTTP_BUFFER_LEN: usize = 2048;
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(5);

const UART_FLUSH_MILLIS: u32 = 20;
const STABLE_AFTER: Duration = Duration::from_secs(10);
const RESTART_DELAY_AFTER_FAILURE: Duration = Duration::from_secs(10);

static HTTP_CONFIG: Config = Config::new(Timeouts {
    write: picoserve::time::Duration::from_secs(5),
    ..Timeouts::const_default()
});

esp_bootloader_esp_idf::esp_app_desc!();

#[esp_rtos::main]
async fn main(spawner: Spawner) -> ! {
    let peripherals = esp_hal::init(esp_hal::Config::default().with_cpu_clock(CpuClock::max()));
    if let Err(e) = esp_idf_style_logger::init() {
        esp_println::println!("failed to initialize the logger: {}", e);
    }
    info!("Version: {}", env!("VERGEN_GIT_SHA"));
    info!("Rust-Version: {}", env!("VERGEN_RUSTC_SEMVER"));

    esp_alloc::heap_allocator!(#[ram(reclaimed)] size: 96 * 1024);
    esp_alloc::heap_allocator!(size: 48 * 1024);

    if run_until_restart_requested(spawner, peripherals)
        .await
        .is_none()
    {
        error!("restarting in {}s", RESTART_DELAY_AFTER_FAILURE.as_secs());
        Timer::after(RESTART_DELAY_AFTER_FAILURE).await;
    }
    info!("restarting");
    restart()
}

async fn run_until_restart_requested(spawner: Spawner, peripherals: Peripherals) -> Option<()> {
    let timers = TimerGroup::new(peripherals.TIMG0);
    esp_rtos::start(timers.timer0, peripherals.FROM_CPU_INTR0);

    let (flash, ota_data_offset) = open_flash(peripherals.FLASH)?;

    let sd_pins = SdPins {
        cmd: peripherals.GPIO15,
        clk: peripherals.GPIO14,
        d0: peripherals.GPIO2,
        d1: peripherals.GPIO4,
        d2: peripherals.GPIO12,
        d3: peripherals.GPIO13,
    };
    let sd_controller = new_controller(peripherals.SDHOST)
        .inspect_err(|e| error!("failed to configure the SD host: {:?}", e))
        .ok()?;
    let card = open_card(&sd_controller, sd_pins, Delay)
        .await
        .inspect_err(|e| error!("failed to initialize the SD card: {:?}", e))
        .ok()?;
    let clock = Clock::default();
    let volume = mount_first_fat32_partition(card, &clock)
        .await
        .inspect_err(|e| error!("failed to mount the SD card: {:?}", e))
        .ok()?;

    let wifi_config = load_wifi_config(&volume)
        .await
        .inspect_err(|e| error!("failed to load the WiFi config: {:?}", e))
        .ok()?;
    let stack = wifi::start(spawner, peripherals.WIFI, &wifi_config)?;
    stack.wait_config_up().await;
    info!("network config: {:?}", stack.config_v4());

    let api = Api::new(volume, flash, ota_data_offset);
    let router = api.router();
    info!("starting server");
    let connections = join_array(core::array::from_fn::<_, MAX_CONNECTIONS, _>(|id| {
        serve_connections(id, stack, &router, api.restart_requested())
    }));
    let background = join(
        sntp::keep_synchronized(stack, &clock),
        confirm_image_when_stable(&api),
    );
    select(connections, background).await;
    Some(())
}

fn open_flash(flash: FLASH<'_>) -> Option<(FlashStorage<'_>, u32)> {
    let mut flash = FlashStorage::new(flash);
    let mut buffer = vec![0; PARTITION_TABLE_MAX_LEN];
    let table = read_partition_table(&mut flash, &mut buffer)
        .inspect_err(|e| error!("failed to read the partition table: {:?}", e))
        .ok()?;
    let ota_data = table
        .find_partition(PartitionType::Data(DataPartitionSubType::Ota))
        .inspect_err(|e| error!("failed to search the OTA data partition: {:?}", e))
        .ok()?
        .filter(|partition| partition.len() == OTA_DATA_LEN);
    if ota_data.is_none() {
        error!("the OTA data partition is missing");
    }
    Some((flash, ota_data?.offset()))
}

async fn serve_connections(
    id: usize,
    stack: Stack<'_>,
    router: &picoserve::Router<impl PathRouter>,
    restart_requested: impl Future<Output = ()>,
) {
    let mut rx_buffer = vec![0; TCP_RX_BUFFER_LEN];
    let mut tx_buffer = vec![0; TCP_TX_BUFFER_LEN];
    let mut http_buffer = vec![0; HTTP_BUFFER_LEN];
    Server::new(router, &HTTP_CONFIG, &mut http_buffer)
        .with_graceful_shutdown(restart_requested, SHUTDOWN_TIMEOUT)
        .listen_and_serve(id, stack, HTTP_PORT, &mut rx_buffer, &mut tx_buffer)
        .await
}

async fn confirm_image_when_stable<D, TP, F>(api: &Api<D, TP, F>)
where
    D: BlockDevice<BLOCK_LEN>,
    TP: TimeProvider,
    F: NorFlash<Error: Debug>,
{
    Timer::after(STABLE_AFTER).await;
    match api.confirm_running_image() {
        Ok(true) => info!("marked the image as functional"),
        Ok(false) => info!("the image is already marked as functional"),
        Err(e) => error!("failed to mark the image as functional: {:?}", e),
    }
}

fn restart() -> ! {
    // A reset discards the log output which is still in the UART FIFO
    BlockingDelay::new().delay_millis(UART_FLUSH_MILLIS);
    software_reset()
}

#[unsafe(no_mangle)]
fn custom_halt() -> ! {
    restart()
}
