mod common;

use common::{FAT32_LBA, LINUX, MemoryCard};
use embassy_futures::block_on;
use embedded_hal_async::delay::DelayNs;
use fota_utils::{FotaImageError, ImageVerifier};
use no_std_loader::{
    sd_card::{MountError, mount_first_fat32_partition},
    update::{FirmwareSlot, Outcome, UpdateError, boot_target_version},
};

const VALID_IMAGE: &[u8] = include_bytes!("../../fota_utils/tests/assets/fourbytes.bin");
const OTHER_VALID_IMAGE: &[u8] = include_bytes!("../../fota_utils/tests/assets/blockstart.bin");
const INVALID_IMAGE: &[u8] = include_bytes!("../../fota_utils/tests/assets/invalid.bin");

const SLOT_CAPACITY: usize = 64 * 1024;
const SECTOR_LEN: usize = 4096;
const LONG_VERSION: &str = "v1.2.3-17-gabcdef0_Some-Feature.bin";

struct MemorySlot {
    flash: Vec<u8>,
    image_len: usize,
    capacity: usize,
    aborted: bool,
    selected: bool,
    drops_writes: bool,
}

impl MemorySlot {
    fn empty() -> Self {
        Self {
            flash: vec![0; SLOT_CAPACITY],
            image_len: 0,
            capacity: SLOT_CAPACITY,
            aborted: false,
            selected: false,
            drops_writes: false,
        }
    }

    fn with_image(image: &[u8]) -> Self {
        let mut slot = Self::empty();
        slot.flash[..image.len()].copy_from_slice(image);
        slot.image_len = image.len();
        slot
    }

    fn image(&self) -> &[u8] {
        &self.flash[..self.image_len]
    }
}

impl FirmwareSlot for MemorySlot {
    type Error = &'static str;

    fn capacity(&self) -> u32 {
        self.capacity as u32
    }

    fn holds_bootable_image(&mut self) -> bool {
        let mut verifier = ImageVerifier::new();
        verifier.update(self.image());
        verifier.finish().is_ok()
    }

    fn is_last_boot_aborted(&mut self) -> Result<bool, Self::Error> {
        Ok(self.aborted)
    }

    fn erase(&mut self, len: u32) -> Result<(), Self::Error> {
        self.flash[..(len as usize).next_multiple_of(SECTOR_LEN)].fill(0xFF);
        self.image_len = 0;
        Ok(())
    }

    fn write(&mut self, offset: u32, data: &[u8]) -> Result<(), Self::Error> {
        if !offset.is_multiple_of(4) || !data.len().is_multiple_of(4) {
            return Err("not aligned");
        }
        if self.drops_writes {
            return Ok(());
        }
        let target = &mut self.flash[offset as usize..][..data.len()];
        if target.iter().any(|byte| *byte != 0xFF) {
            return Err("not erased");
        }
        target.copy_from_slice(data);
        self.image_len = offset as usize + data.len();
        Ok(())
    }

    fn select_for_next_boot(&mut self) -> Result<(), Self::Error> {
        self.selected = true;
        Ok(())
    }
}

#[derive(Default)]
struct RecordedDelay {
    waited_ns: u64,
}

impl DelayNs for RecordedDelay {
    async fn delay_ns(&mut self, ns: u32) {
        self.waited_ns += u64::from(ns);
    }
}

struct Run {
    result: Result<Outcome, String>,
    waited_seconds: u64,
}

fn run(card: &mut MemoryCard, slot: &mut MemorySlot) -> Run {
    let mut delay = RecordedDelay::default();
    let result = block_on(async {
        let volume = mount_first_fat32_partition(card).await.unwrap();
        boot_target_version(&volume, slot, &mut delay)
            .await
            .map_err(|e| match e {
                UpdateError::InvalidImage(FotaImageError::InvalidHash) => "invalid hash".into(),
                UpdateError::InvalidImage(FotaImageError::TooShort) => "too short".into(),
                UpdateError::SdCard(embedded_fatfs::Error::NotFound) => "not found".into(),
                UpdateError::SdCard(embedded_fatfs::Error::NotEnoughSpace) => "card full".into(),
                other => format!("{other:?}"),
            })
    });
    Run {
        result,
        waited_seconds: delay.waited_ns / 1_000_000_000,
    }
}

fn card(current: Option<&str>, target: &str, image: &[u8]) -> MemoryCard {
    let mut card = MemoryCard::with_fat32_partition(32);
    if let Some(current) = current {
        card.write_file("firmware/current", current.as_bytes());
    }
    card.write_file("firmware/target", target.as_bytes());
    card.write_file(&format!("firmware/versions/{}", target.trim()), image);
    card
}

fn assert_updated(card: &mut MemoryCard, version: &str, image: &[u8]) {
    let mut slot = MemorySlot::with_image(OTHER_VALID_IMAGE);

    let run = run(card, &mut slot);

    assert_eq!(run.result, Ok(Outcome::Updated));
    assert_eq!(&slot.flash[..image.len()], image);
    assert!(slot.selected);
    assert_eq!(
        card.read_file("firmware/current").as_deref(),
        Some(version.as_bytes())
    );
}

#[test]
fn different_version_is_flashed() {
    let mut card = card(Some("v1"), "v2", VALID_IMAGE);

    assert_updated(&mut card, "v2", VALID_IMAGE);
}

#[test]
fn long_file_names_and_trailing_newlines_are_supported() {
    let target = format!("{LONG_VERSION}\r\n");
    let mut card = card(Some("v1\n"), &target, VALID_IMAGE);

    assert_updated(&mut card, LONG_VERSION, VALID_IMAGE);
}

#[test]
fn missing_current_version_is_flashed() {
    let mut card = card(None, "v2", VALID_IMAGE);

    assert_updated(&mut card, "v2", VALID_IMAGE);
}

#[test]
fn empty_current_version_is_flashed() {
    let mut card = card(Some(""), "v2", VALID_IMAGE);

    assert_updated(&mut card, "v2", VALID_IMAGE);
}

#[test]
fn shorter_version_replaces_the_whole_current_file() {
    let mut card = card(Some(LONG_VERSION), "v2", VALID_IMAGE);

    assert_updated(&mut card, "v2", VALID_IMAGE);
}

#[test]
fn equal_version_is_not_flashed_again() {
    let mut card = card(Some("v2"), "v2\n", VALID_IMAGE);
    let mut slot = MemorySlot::with_image(OTHER_VALID_IMAGE);

    let run = run(&mut card, &mut slot);

    assert_eq!(run.result, Ok(Outcome::AlreadyUpToDate));
    assert_eq!(run.waited_seconds, 0);
    assert_eq!(slot.image(), OTHER_VALID_IMAGE);
    assert!(slot.selected);
}

#[test]
fn equal_version_waits_after_an_aborted_boot() {
    let mut card = card(Some("v2"), "v2", VALID_IMAGE);
    let mut slot = MemorySlot::with_image(VALID_IMAGE);
    slot.aborted = true;

    let run = run(&mut card, &mut slot);

    assert_eq!(run.result, Ok(Outcome::AlreadyUpToDate));
    assert_eq!(run.waited_seconds, 60);
    assert!(slot.selected);
}

#[test]
fn equal_version_repairs_a_broken_flash() {
    let mut card = card(Some("v2"), "v2", VALID_IMAGE);
    let mut slot = MemorySlot::empty();

    let run = run(&mut card, &mut slot);

    assert_eq!(run.result, Ok(Outcome::Updated));
    assert_eq!(&slot.flash[..VALID_IMAGE.len()], VALID_IMAGE);
    assert!(slot.selected);
}

fn assert_rejected_before_flashing(card: &mut MemoryCard, slot: &mut MemorySlot, error: &str) {
    let run = run(card, slot);

    assert_eq!(run.result, Err(error.to_owned()));
    assert_eq!(slot.image(), OTHER_VALID_IMAGE);
    assert!(!slot.selected);
    assert_eq!(card.read_file("firmware/current").unwrap(), b"v1");
}

#[test]
fn invalid_image_is_not_flashed() {
    let mut card = card(Some("v1"), "v2", INVALID_IMAGE);
    let mut slot = MemorySlot::with_image(OTHER_VALID_IMAGE);

    assert_rejected_before_flashing(&mut card, &mut slot, "invalid hash");
}

#[test]
fn empty_image_is_not_flashed() {
    let mut card = card(Some("v1"), "v2", &[]);
    let mut slot = MemorySlot::with_image(OTHER_VALID_IMAGE);

    assert_rejected_before_flashing(&mut card, &mut slot, "too short");
}

#[test]
fn too_large_image_is_not_flashed() {
    let mut card = card(Some("v1"), "v2", VALID_IMAGE);
    let mut slot = MemorySlot::with_image(OTHER_VALID_IMAGE);
    slot.capacity = VALID_IMAGE.len() - 1;

    let error = format!(
        "ImageTooLarge {{ len: {}, capacity: {} }}",
        VALID_IMAGE.len(),
        slot.capacity
    );
    assert_rejected_before_flashing(&mut card, &mut slot, &error);
}

#[test]
fn missing_image_is_reported() {
    let mut card = card(Some("v1"), "v2", VALID_IMAGE);
    card.write_file("firmware/target", b"v3");
    let mut slot = MemorySlot::with_image(OTHER_VALID_IMAGE);

    assert_rejected_before_flashing(&mut card, &mut slot, "not found");
}

#[test]
fn empty_target_version_is_reported() {
    let mut card = card(Some("v1"), "v2", VALID_IMAGE);
    card.write_file("firmware/target", b"\n");
    let mut slot = MemorySlot::with_image(OTHER_VALID_IMAGE);

    assert_rejected_before_flashing(&mut card, &mut slot, "NoTargetVersion");
}

#[test]
fn failed_flashing_does_not_select_the_partition() {
    let mut card = card(Some("v1"), "v2", VALID_IMAGE);
    let mut slot = MemorySlot::with_image(OTHER_VALID_IMAGE);
    slot.drops_writes = true;

    let run = run(&mut card, &mut slot);

    assert_eq!(run.result, Err("FlashedImageNotBootable".to_owned()));
    assert!(!slot.selected);
    assert_eq!(card.read_file("firmware/current").unwrap(), b"v1");
}

#[test]
fn card_is_cleanly_unmounted_after_an_update() {
    let mut card = card(Some("v1"), "v2", VALID_IMAGE);

    assert_updated(&mut card, "v2", VALID_IMAGE);

    assert!(!card.is_dirty());
}

#[test]
fn already_dirty_card_is_updated_but_stays_dirty() {
    let mut card = card(Some("v1"), "v2", VALID_IMAGE);
    card.mark_dirty();

    assert_updated(&mut card, "v2", VALID_IMAGE);

    assert!(card.is_dirty());
}

#[test]
fn card_is_cleanly_unmounted_after_a_failed_write() {
    let mut card = MemoryCard::new(1);
    let (start, sectors) = (2048, 80_000);
    card.write_partition_table(&[(FAT32_LBA, start, sectors)]);
    card.format_fat32(start, sectors);
    card.write_file("firmware/target", b"v2");
    card.write_file("firmware/versions/v2", VALID_IMAGE);
    card.fill_up();

    let run = run(&mut card, &mut MemorySlot::empty());

    assert_eq!(run.result, Err("card full".to_owned()));
    assert!(!card.is_dirty());
}

#[test]
fn first_fat32_partition_is_used() {
    let mut card = MemoryCard::new(8);
    card.write_partition_table(&[
        (LINUX, 2048, 200_000),
        (FAT32_LBA, 204_800, 4_000_000),
        (FAT32_LBA, 6_000_000, 4_000_000),
    ]);
    card.format_fat32(204_800, 4_000_000);
    card.write_file("firmware/target", b"v2");
    card.write_file("firmware/versions/v2", VALID_IMAGE);

    assert_updated(&mut card, "v2", VALID_IMAGE);
}

#[test]
fn card_without_fat32_partition_is_rejected() {
    let mut card = MemoryCard::new(8);
    card.write_partition_table(&[(LINUX, 2048, 200_000)]);

    let result = block_on(mount_first_fat32_partition(card));

    assert!(matches!(result, Err(MountError::NoFat32Partition)));
}

#[test]
fn card_without_partition_table_is_rejected() {
    let result = block_on(mount_first_fat32_partition(MemoryCard::new(8)));

    assert!(matches!(
        result,
        Err(MountError::PartitionTable(mbrman::Error::InvalidSignature))
    ));
}
