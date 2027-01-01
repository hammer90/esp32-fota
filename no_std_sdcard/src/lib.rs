#![no_std]

#[cfg(feature = "esp32")]
pub mod esp32;
#[cfg(feature = "simulated")]
pub mod simulated;

use core::slice;

use aligned::Aligned;
use block_device_adapters::{BufStream, BufStreamError, StreamSlice, StreamSliceError};
use block_device_driver::BlockDevice;
use embedded_fatfs::{FileSystem, FsOptions, LossyOemCpConverter, TimeProvider};
use log::warn;
use mbrman::MBRHeader;

pub const BLOCK_LEN: usize = 512;

const FAT32_CHS: u8 = 0x0B;
const FAT32_LBA: u8 = 0x0C;

pub type FatPartition<D> = StreamSlice<BufStream<D, BLOCK_LEN>>;
pub type FatVolume<D, TP> = FileSystem<FatPartition<D>, TP, LossyOemCpConverter>;
pub type VolumeError<E> = StreamSliceError<BufStreamError<E>>;

#[derive(Debug)]
pub enum MountError<E: core::fmt::Debug> {
    Card(E),
    PartitionTable(mbrman::Error),
    NoFat32Partition,
    Partition(VolumeError<E>),
    FileSystem(embedded_fatfs::Error<VolumeError<E>>),
}

pub async fn mount_first_fat32_partition<D: BlockDevice<BLOCK_LEN>, TP: TimeProvider>(
    mut card: D,
    time_provider: TP,
) -> Result<FatVolume<D, TP>, MountError<D::Error>> {
    let mut boot_sector: Aligned<D::Align, [u8; BLOCK_LEN]> = Aligned([0; BLOCK_LEN]);
    card.read(0, slice::from_mut(&mut boot_sector))
        .await
        .map_err(MountError::Card)?;

    let partition_table =
        MBRHeader::from_bytes(&boot_sector).map_err(MountError::PartitionTable)?;
    let (_, partition) = partition_table
        .iter()
        .find(|(_, partition)| matches!(partition.sys, FAT32_CHS | FAT32_LBA))
        .ok_or(MountError::NoFat32Partition)?;

    let start = u64::from(partition.starting_lba) * BLOCK_LEN as u64;
    let end = start + u64::from(partition.sectors) * BLOCK_LEN as u64;
    let partition = StreamSlice::new(BufStream::new(card), start, end)
        .await
        .map_err(MountError::Partition)?;

    let volume = FileSystem::new(partition, FsOptions::new().time_provider(time_provider))
        .await
        .map_err(MountError::FileSystem)?;
    let status = volume
        .read_status_flags()
        .await
        .map_err(MountError::FileSystem)?;
    if status.dirty() {
        warn!("the SD card was not cleanly unmounted the last time, fsck or chkdsk can repair it");
    }
    Ok(volume)
}
