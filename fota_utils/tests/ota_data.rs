use embedded_storage_inmemory::MemFlash;
use fota_utils::ota_data::{
    confirm_running_image, is_last_boot_aborted, select_factory_partition, select_ota_partition,
    OTA_DATA_LEN, SECTOR_LEN,
};

const OTA_DATA_OFFSET: u32 = SECTOR_LEN;
const FLASH_LEN: u32 = OTA_DATA_OFFSET + OTA_DATA_LEN + SECTOR_LEN;
const STATE_PENDING_VERIFY: u32 = 1;
const STATE_VALID: u32 = 2;
const STATE_ABORTED: u32 = 4;

type MemoryFlash = MemFlash<{ FLASH_LEN as usize }, { SECTOR_LEN as usize }, 4>;

fn erased_flash() -> MemoryFlash {
    MemFlash::new(0xFF)
}

fn entry(flash: &mut MemoryFlash, sector: u32) -> &mut [u8] {
    let start = (OTA_DATA_OFFSET + sector * SECTOR_LEN) as usize;
    &mut flash.mem[start..start + 32]
}

fn set_entry(flash: &mut MemoryFlash, sector: u32, sequence: u32, state: u32, crc: u32) {
    let entry = entry(flash, sector);
    entry[0..4].copy_from_slice(&sequence.to_le_bytes());
    entry[24..28].copy_from_slice(&state.to_le_bytes());
    entry[28..32].copy_from_slice(&crc.to_le_bytes());
}

// Sequences with their CRCs as calculated by esp_rom_crc32_le
const SEQUENCE_1: (u32, u32) = (1, 0x4743_989A);
const SEQUENCE_2: (u32, u32) = (2, 0x55F6_3774);

#[test]
fn selected_partition_is_a_new_image_for_the_bootloader() {
    let mut flash = erased_flash();

    select_ota_partition(&mut flash, OTA_DATA_OFFSET).unwrap();

    let mut expected = [0xFF; 32];
    expected[0..4].copy_from_slice(&SEQUENCE_1.0.to_le_bytes());
    expected[24..28].copy_from_slice(&0_u32.to_le_bytes());
    expected[28..32].copy_from_slice(&SEQUENCE_1.1.to_le_bytes());
    assert_eq!(entry(&mut flash, 0), expected);
    assert_eq!(entry(&mut flash, 1), [0xFF; 32]);
}

#[test]
fn selecting_replaces_leftover_entries_only() {
    let mut flash = erased_flash();
    flash.mem.fill(0);
    set_entry(&mut flash, 0, SEQUENCE_1.0, STATE_ABORTED, SEQUENCE_1.1);
    set_entry(&mut flash, 1, SEQUENCE_2.0, STATE_VALID, SEQUENCE_2.1);

    select_ota_partition(&mut flash, OTA_DATA_OFFSET).unwrap();

    assert_eq!(entry(&mut flash, 1), [0xFF; 32]);
    assert!(!is_last_boot_aborted(&mut flash, OTA_DATA_OFFSET).unwrap());
    let behind = (OTA_DATA_OFFSET + OTA_DATA_LEN) as usize;
    assert!(flash.mem[..OTA_DATA_OFFSET as usize]
        .iter()
        .all(|b| *b == 0));
    assert!(flash.mem[behind..].iter().all(|b| *b == 0));
}

#[test]
fn erased_ota_data_is_not_aborted() {
    let mut flash = erased_flash();

    assert!(!is_last_boot_aborted(&mut flash, OTA_DATA_OFFSET).unwrap());
}

#[test]
fn aborted_state_is_detected_in_both_sectors() {
    for sector in 0..2 {
        let mut flash = erased_flash();
        set_entry(
            &mut flash,
            sector,
            SEQUENCE_2.0,
            STATE_ABORTED,
            SEQUENCE_2.1,
        );

        assert!(is_last_boot_aborted(&mut flash, OTA_DATA_OFFSET).unwrap());
    }
}

#[test]
fn other_states_are_not_aborted() {
    for state in [STATE_PENDING_VERIFY, STATE_VALID, u32::MAX] {
        let mut flash = erased_flash();
        set_entry(&mut flash, 0, SEQUENCE_1.0, state, SEQUENCE_1.1);

        assert!(!is_last_boot_aborted(&mut flash, OTA_DATA_OFFSET).unwrap());
    }
}

#[test]
fn entry_with_wrong_crc_is_ignored() {
    let mut flash = erased_flash();
    set_entry(&mut flash, 0, SEQUENCE_1.0, STATE_ABORTED, SEQUENCE_2.1);

    assert!(!is_last_boot_aborted(&mut flash, OTA_DATA_OFFSET).unwrap());
}

#[test]
fn pending_image_is_confirmed_in_both_sectors() {
    for sector in 0..2 {
        let mut flash = erased_flash();
        set_entry(
            &mut flash,
            sector,
            SEQUENCE_2.0,
            STATE_PENDING_VERIFY,
            SEQUENCE_2.1,
        );

        assert!(confirm_running_image(&mut flash, OTA_DATA_OFFSET).unwrap());

        let mut expected = erased_flash();
        set_entry(
            &mut expected,
            sector,
            SEQUENCE_2.0,
            STATE_VALID,
            SEQUENCE_2.1,
        );
        assert!(flash.mem == expected.mem);
    }
}

#[test]
fn only_pending_images_are_confirmed() {
    for state in [STATE_VALID, STATE_ABORTED, u32::MAX] {
        let mut flash = erased_flash();
        set_entry(&mut flash, 0, SEQUENCE_1.0, state, SEQUENCE_1.1);
        let before = flash.mem;

        assert!(!confirm_running_image(&mut flash, OTA_DATA_OFFSET).unwrap());

        assert!(flash.mem == before);
    }
}

#[test]
fn erased_ota_data_is_not_confirmed() {
    let mut flash = erased_flash();

    assert!(!confirm_running_image(&mut flash, OTA_DATA_OFFSET).unwrap());
}

#[test]
fn factory_partition_is_selected_by_erasing_the_ota_data_only() {
    let mut flash = erased_flash();
    flash.mem.fill(0);

    select_factory_partition(&mut flash, OTA_DATA_OFFSET).unwrap();

    assert_eq!(entry(&mut flash, 0), [0xFF; 32]);
    assert_eq!(entry(&mut flash, 1), [0xFF; 32]);
    let behind = (OTA_DATA_OFFSET + OTA_DATA_LEN) as usize;
    assert!(flash.mem[..OTA_DATA_OFFSET as usize]
        .iter()
        .all(|b| *b == 0));
    assert!(flash.mem[behind..].iter().all(|b| *b == 0));
}
