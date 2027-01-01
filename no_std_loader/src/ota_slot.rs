use esp_bootloader_esp_idf::partitions::{
    self, PARTITION_TABLE_MAX_LEN, PartitionEntry, PartitionTable, read_partition_table,
};
use esp_hal::peripherals::FLASH;
use esp_storage::{FlashStorage, FlashStorageError};
use fota_utils::ota_data::{self, OTA_DATA_LEN, SECTOR_LEN};
use log::{info, warn};
use no_std_loader::update::FirmwareSlot;

const TYPE_APP: u8 = 0;
const TYPE_DATA: u8 = 1;
const SUBTYPE_DATA_OTA: u8 = 0;
const SUBTYPES_APP_OTA: core::ops::Range<u8> = 0x10..0x20;

#[derive(Debug)]
pub enum OtaSlotError {
    #[expect(dead_code, reason = "only printed")]
    PartitionTable(partitions::Error),
    #[expect(dead_code, reason = "only printed")]
    UnsupportedNumberOfOtaPartitions(usize),
    NoOtaData,
}

pub struct OtaSlot<'d> {
    flash: FlashStorage<'d>,
    app: PartitionEntry,
    ota_data_offset: u32,
}

impl<'d> OtaSlot<'d> {
    pub fn new(flash: FLASH<'d>) -> Result<Self, OtaSlotError> {
        let mut flash = FlashStorage::new(flash);
        let mut buffer = [0; PARTITION_TABLE_MAX_LEN];
        let table =
            read_partition_table(&mut flash, &mut buffer).map_err(OtaSlotError::PartitionTable)?;

        let app = find_only_ota_partition(&table)?;
        info!("OTA partition: {:?}", app);
        let ota_data = table
            .iter()
            .find(|entry| entry.raw_type() == TYPE_DATA && entry.raw_subtype() == SUBTYPE_DATA_OTA)
            .filter(|entry| entry.len() == OTA_DATA_LEN)
            .ok_or(OtaSlotError::NoOtaData)?;
        info!("OTA data partition: {:?}", ota_data);

        Ok(Self {
            flash,
            app,
            ota_data_offset: ota_data.offset(),
        })
    }
}

fn find_only_ota_partition(table: &PartitionTable<'_>) -> Result<PartitionEntry, OtaSlotError> {
    let is_ota_app = |entry: &PartitionEntry| {
        entry.raw_type() == TYPE_APP && SUBTYPES_APP_OTA.contains(&entry.raw_subtype())
    };
    let count = table.iter().filter(is_ota_app).count();
    table
        .iter()
        .find(is_ota_app)
        .filter(|_| count == 1)
        .ok_or(OtaSlotError::UnsupportedNumberOfOtaPartitions(count))
}

impl FirmwareSlot for OtaSlot<'_> {
    type Error = FlashStorageError;

    fn capacity(&self) -> u32 {
        self.app.len()
    }

    fn holds_bootable_image(&mut self) -> bool {
        self.app
            .sha256(&mut self.flash)
            .inspect_err(|e| warn!("failed to validate the OTA partition: {:?}", e))
            .is_ok()
    }

    fn is_last_boot_aborted(&mut self) -> Result<bool, Self::Error> {
        ota_data::is_last_boot_aborted(&mut self.flash, self.ota_data_offset)
    }

    fn erase(&mut self, len: u32) -> Result<(), Self::Error> {
        let start = self.app.offset();
        self.flash
            .erase(start, start + len.next_multiple_of(SECTOR_LEN))
    }

    fn write(&mut self, offset: u32, data: &[u8]) -> Result<(), Self::Error> {
        self.flash.write_nor(self.app.offset() + offset, data)
    }

    fn select_for_next_boot(&mut self) -> Result<(), Self::Error> {
        info!("setting boot partition");
        ota_data::select_ota_partition(&mut self.flash, self.ota_data_offset)
    }
}
