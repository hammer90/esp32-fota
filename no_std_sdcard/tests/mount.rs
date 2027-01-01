use embassy_futures::block_on;
use embedded_fatfs::NullTimeProvider;
use no_std_sdcard::{
    MountError, mount_first_fat32_partition,
    simulated::{LINUX, MemoryCard},
};

#[test]
fn card_without_fat32_partition_is_rejected() {
    let mut card = MemoryCard::new(8);
    card.write_partition_table(&[(LINUX, 2048, 200_000)]);

    let result = block_on(mount_first_fat32_partition(card, NullTimeProvider::new()));

    assert!(matches!(result, Err(MountError::NoFat32Partition)));
}

#[test]
fn card_without_partition_table_is_rejected() {
    let result = block_on(mount_first_fat32_partition(
        MemoryCard::new(8),
        NullTimeProvider::new(),
    ));

    assert!(matches!(
        result,
        Err(MountError::PartitionTable(mbrman::Error::InvalidSignature))
    ));
}
