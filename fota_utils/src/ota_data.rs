//! The part of ESP-IDF's `esp_ota_ops.c` needed to boot a single OTA partition with rollback support.

use embedded_storage::nor_flash::{NorFlash, ReadNorFlash};

pub const SECTOR_LEN: u32 = 4096;
pub const OTA_DATA_LEN: u32 = 2 * SECTOR_LEN;

const ENTRY_LEN: usize = 32;
const UNUSED_SEQUENCE: u32 = u32::MAX;
const FIRST_SEQUENCE: u32 = 1;

const STATE_NEW: u32 = 0;
const STATE_PENDING_VERIFY: u32 = 1;
const STATE_VALID: u32 = 2;
const STATE_ABORTED: u32 = 4;

#[repr(C, align(4))]
struct SelectEntry([u8; ENTRY_LEN]);

impl SelectEntry {
    fn new_image() -> Self {
        let mut entry = [0xFF; ENTRY_LEN];
        entry[0..4].copy_from_slice(&FIRST_SEQUENCE.to_le_bytes());
        entry[24..28].copy_from_slice(&STATE_NEW.to_le_bytes());
        entry[28..32].copy_from_slice(&crc32(FIRST_SEQUENCE).to_le_bytes());
        Self(entry)
    }

    fn word(&self, offset: usize) -> u32 {
        let bytes = &self.0[offset..offset + 4];
        u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
    }

    fn is_valid(&self) -> bool {
        let sequence = self.word(0);
        sequence != UNUSED_SEQUENCE && self.word(28) == crc32(sequence)
    }

    fn state(&self) -> u32 {
        self.word(24)
    }

    fn set_state(&mut self, state: u32) {
        self.0[24..28].copy_from_slice(&state.to_le_bytes());
    }
}

fn crc32(sequence: u32) -> u32 {
    const POLYNOMIAL: u32 = 0xEDB8_8320;
    let shifted_out = (0..u32::BITS).fold(sequence, |crc, _| (crc >> 1) ^ (POLYNOMIAL * (crc & 1)));
    !shifted_out
}

struct ActiveEntry {
    entry: SelectEntry,
    offset: u32,
}

fn read_active_entry<F: ReadNorFlash>(
    flash: &mut F,
    ota_data_offset: u32,
) -> Result<Option<ActiveEntry>, F::Error> {
    for sector in 0..2 {
        let offset = ota_data_offset + sector * SECTOR_LEN;
        let mut entry = SelectEntry([0; ENTRY_LEN]);
        flash.read(offset, &mut entry.0)?;
        if entry.is_valid() {
            return Ok(Some(ActiveEntry { entry, offset }));
        }
    }
    Ok(None)
}

pub fn is_last_boot_aborted<F: ReadNorFlash>(
    flash: &mut F,
    ota_data_offset: u32,
) -> Result<bool, F::Error> {
    let active = read_active_entry(flash, ota_data_offset)?;
    Ok(active.is_some_and(|active| active.entry.state() == STATE_ABORTED))
}

/// Keeps the bootloader from rolling back to the factory partition, returns false if there is nothing to confirm.
pub fn confirm_running_image<F: NorFlash>(
    flash: &mut F,
    ota_data_offset: u32,
) -> Result<bool, F::Error> {
    let pending = read_active_entry(flash, ota_data_offset)?
        .filter(|active| active.entry.state() == STATE_PENDING_VERIFY);
    let Some(ActiveEntry { mut entry, offset }) = pending else {
        return Ok(false);
    };
    entry.set_state(STATE_VALID);
    flash.erase(offset, offset + SECTOR_LEN)?;
    flash.write(offset, &entry.0)?;
    Ok(true)
}

pub fn select_ota_partition<F: NorFlash>(
    flash: &mut F,
    ota_data_offset: u32,
) -> Result<(), F::Error> {
    // Every sequence number selects the only OTA partition, a leftover valid entry would bypass the rollback
    select_factory_partition(flash, ota_data_offset)?;
    flash.write(ota_data_offset, &SelectEntry::new_image().0)
}

pub fn select_factory_partition<F: NorFlash>(
    flash: &mut F,
    ota_data_offset: u32,
) -> Result<(), F::Error> {
    flash.erase(ota_data_offset, ota_data_offset + OTA_DATA_LEN)
}
