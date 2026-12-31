use std::convert::Infallible;

use embedded_storage::nor_flash::{ErrorType, NorFlash, ReadNorFlash};
use no_std_loader::ota_data::{
    OTA_DATA_LEN, SECTOR_LEN, is_last_boot_aborted, select_ota_partition,
};

const OTA_DATA_OFFSET: u32 = SECTOR_LEN;
const STATE_PENDING_VERIFY: u32 = 1;
const STATE_VALID: u32 = 2;
const STATE_ABORTED: u32 = 4;

struct MemoryFlash(Vec<u8>);

impl MemoryFlash {
    fn erased() -> Self {
        Self(vec![
            0xFF;
            (OTA_DATA_OFFSET + OTA_DATA_LEN + SECTOR_LEN) as usize
        ])
    }

    fn entry(&mut self, sector: u32) -> &mut [u8] {
        let start = (OTA_DATA_OFFSET + sector * SECTOR_LEN) as usize;
        &mut self.0[start..start + 32]
    }

    fn set_entry(&mut self, sector: u32, sequence: u32, state: u32, crc: u32) {
        let entry = self.entry(sector);
        entry[0..4].copy_from_slice(&sequence.to_le_bytes());
        entry[24..28].copy_from_slice(&state.to_le_bytes());
        entry[28..32].copy_from_slice(&crc.to_le_bytes());
    }
}

impl ErrorType for MemoryFlash {
    type Error = Infallible;
}

impl ReadNorFlash for MemoryFlash {
    const READ_SIZE: usize = 4;

    fn read(&mut self, offset: u32, bytes: &mut [u8]) -> Result<(), Infallible> {
        bytes.copy_from_slice(&self.0[offset as usize..][..bytes.len()]);
        Ok(())
    }

    fn capacity(&self) -> usize {
        self.0.len()
    }
}

impl NorFlash for MemoryFlash {
    const WRITE_SIZE: usize = 4;
    const ERASE_SIZE: usize = SECTOR_LEN as usize;

    fn erase(&mut self, from: u32, to: u32) -> Result<(), Infallible> {
        assert!(from.is_multiple_of(SECTOR_LEN) && to.is_multiple_of(SECTOR_LEN));
        self.0[from as usize..to as usize].fill(0xFF);
        Ok(())
    }

    fn write(&mut self, offset: u32, bytes: &[u8]) -> Result<(), Infallible> {
        for (cell, byte) in self.0[offset as usize..].iter_mut().zip(bytes) {
            *cell &= byte;
        }
        Ok(())
    }
}

// Sequences with their CRCs as calculated by esp_rom_crc32_le
const SEQUENCE_1: (u32, u32) = (1, 0x4743_989A);
const SEQUENCE_2: (u32, u32) = (2, 0x55F6_3774);

#[test]
fn selected_partition_is_a_new_image_for_the_bootloader() {
    let mut flash = MemoryFlash::erased();

    select_ota_partition(&mut flash, OTA_DATA_OFFSET).unwrap();

    let mut expected = [0xFF; 32];
    expected[0..4].copy_from_slice(&SEQUENCE_1.0.to_le_bytes());
    expected[24..28].copy_from_slice(&0_u32.to_le_bytes());
    expected[28..32].copy_from_slice(&SEQUENCE_1.1.to_le_bytes());
    assert_eq!(flash.entry(0), expected);
    assert_eq!(flash.entry(1), [0xFF; 32]);
}

#[test]
fn selecting_replaces_leftover_entries_only() {
    let mut flash = MemoryFlash::erased();
    flash.0.fill(0);
    flash.set_entry(0, SEQUENCE_1.0, STATE_ABORTED, SEQUENCE_1.1);
    flash.set_entry(1, SEQUENCE_2.0, STATE_VALID, SEQUENCE_2.1);

    select_ota_partition(&mut flash, OTA_DATA_OFFSET).unwrap();

    assert_eq!(flash.entry(1), [0xFF; 32]);
    assert!(!is_last_boot_aborted(&mut flash, OTA_DATA_OFFSET).unwrap());
    let behind = (OTA_DATA_OFFSET + OTA_DATA_LEN) as usize;
    assert!(flash.0[..OTA_DATA_OFFSET as usize].iter().all(|b| *b == 0));
    assert!(flash.0[behind..].iter().all(|b| *b == 0));
}

#[test]
fn erased_ota_data_is_not_aborted() {
    let mut flash = MemoryFlash::erased();

    assert!(!is_last_boot_aborted(&mut flash, OTA_DATA_OFFSET).unwrap());
}

#[test]
fn aborted_state_is_detected_in_both_sectors() {
    for sector in 0..2 {
        let mut flash = MemoryFlash::erased();
        flash.set_entry(sector, SEQUENCE_2.0, STATE_ABORTED, SEQUENCE_2.1);

        assert!(is_last_boot_aborted(&mut flash, OTA_DATA_OFFSET).unwrap());
    }
}

#[test]
fn other_states_are_not_aborted() {
    for state in [STATE_PENDING_VERIFY, STATE_VALID, u32::MAX] {
        let mut flash = MemoryFlash::erased();
        flash.set_entry(0, SEQUENCE_1.0, state, SEQUENCE_1.1);

        assert!(!is_last_boot_aborted(&mut flash, OTA_DATA_OFFSET).unwrap());
    }
}

#[test]
fn entry_with_wrong_crc_is_ignored() {
    let mut flash = MemoryFlash::erased();
    flash.set_entry(0, SEQUENCE_1.0, STATE_ABORTED, SEQUENCE_2.1);

    assert!(!is_last_boot_aborted(&mut flash, OTA_DATA_OFFSET).unwrap());
}
