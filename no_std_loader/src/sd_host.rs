use embedded_hal_async::delay::DelayNs;
use esp_hal::{
    Async,
    delay::Delay,
    gpio::{Input, InputConfig, InputPin, Pull},
    peripherals::{GPIO2, GPIO4, GPIO12, GPIO13, GPIO14, GPIO15, SDHOST},
    sdmmc::{BusWidth, Config, ConfigError, SdHostController, Slot, SlotConfig},
};
use log::info;
use no_std_loader::sd_card::BLOCK_LEN;
use sdio::{Addressable, BlockDevice, MmcError, sd::Card};

const HOST_SLOT: u8 = 1;
const IDENTIFICATION_FREQUENCY_HZ: u32 = 400_000;
const CARD_FREQUENCY_HZ: u32 = 20_000_000;

pub type SdCard<'d> = BlockDevice<Card, Slot<'d, HOST_SLOT, Async>, BusyWaitDelay, BLOCK_LEN>;

pub struct SdPins<'d> {
    pub cmd: GPIO15<'d>,
    pub clk: GPIO14<'d>,
    pub d0: GPIO2<'d>,
    pub d1: GPIO4<'d>,
    pub d2: GPIO12<'d>,
    pub d3: GPIO13<'d>,
}

impl SdPins<'_> {
    // The ESP32 starts with pull-downs on the data pins and the SDMMC driver keeps them,
    // but a card seeing a low D3 while it is reset switches to SPI mode until its next power cycle
    fn pull_up(&mut self) {
        pull_up(self.cmd.reborrow());
        pull_up(self.d0.reborrow());
        pull_up(self.d1.reborrow());
        pull_up(self.d2.reborrow());
        pull_up(self.d3.reborrow());
    }
}

fn pull_up(pin: impl InputPin) {
    Input::new(pin, InputConfig::default().with_pull(Pull::Up));
}

pub struct BusyWaitDelay;

impl DelayNs for BusyWaitDelay {
    async fn delay_ns(&mut self, ns: u32) {
        embedded_hal::delay::DelayNs::delay_ns(&mut Delay::new(), ns);
    }
}

pub fn new_controller(sd_host: SDHOST<'_>) -> Result<SdHostController<'_>, ConfigError> {
    SdHostController::new(sd_host, Config::default())
}

#[derive(Debug)]
pub enum SdHostError {
    #[expect(dead_code, reason = "only printed")]
    Slot(ConfigError),
    #[expect(dead_code, reason = "only printed")]
    Bus(esp_hal::sdmmc::Error),
    #[expect(dead_code, reason = "only printed")]
    Card(MmcError),
}

pub async fn open_card<'d>(
    controller: &'d SdHostController<'_>,
    mut pins: SdPins<'d>,
) -> Result<SdCard<'d>, SdHostError> {
    pins.pull_up();
    let mut slot = controller
        .slot::<HOST_SLOT>(SlotConfig::default())
        .map_err(SdHostError::Slot)?
        .with_cmd(pins.cmd)
        .with_clk(pins.clk)
        .with_data0(pins.d0)
        .with_data1(pins.d1)
        .with_data2(pins.d2)
        .with_data3(pins.d3);
    // esp-hal 1.2 sends the wake-up clocks with the previous frequency, idle cards only support 400 kHz
    slot.set_bus_low_level(BusWidth::Bit1, IDENTIFICATION_FREQUENCY_HZ)
        .map_err(SdHostError::Bus)?;

    let card = BlockDevice::new_sd_card(slot.into_async(), CARD_FREQUENCY_HZ, BusyWaitDelay)
        .await
        .map_err(SdHostError::Card)?;
    info!(
        "card size: {} MB, frequency: {} MHz",
        card.card().capacity_bytes() / (1024 * 1024),
        card.freq() / 1_000_000,
    );
    Ok(card)
}
