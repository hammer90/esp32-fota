extern crate alloc;

use alloc::{collections::BTreeMap, vec::Vec};
use core::convert::Infallible;

use crate::BLOCK_LEN;
use aligned::{A4, Aligned};
use block_device_adapters::{BufStream, StreamSlice};
use block_device_driver::BlockDevice;
use embassy_futures::block_on;
use embedded_fatfs::{FatType, FileSystem, FormatVolumeOptions, FsOptions, format_volume};
use embedded_io_async::{Read, Write};
use mbrman::{MBRHeader, MBRPartitionEntry};

pub const FAT32_LBA: u8 = 0x0C;
pub const LINUX: u8 = 0x83;

type Block = Aligned<A4, [u8; BLOCK_LEN]>;

/// Only stores blocks which are not zero, so cards can have a realistic size.
pub struct MemoryCard {
    blocks: BTreeMap<u32, Block>,
    block_count: u32,
}

impl MemoryCard {
    pub fn new(size_in_gb: u64) -> Self {
        Self {
            blocks: BTreeMap::new(),
            block_count: u32::try_from(size_in_gb * 1_000_000_000 / BLOCK_LEN as u64).unwrap(),
        }
    }

    pub fn with_fat32_partition(size_in_gb: u64) -> Self {
        let mut card = Self::new(size_in_gb);
        let start = 8192;
        let sectors = card.block_count - start;
        card.write_partition_table(&[(FAT32_LBA, start, sectors)]);
        card.format_fat32(start, sectors);
        card
    }

    pub fn write_partition_table(&mut self, partitions: &[(u8, u32, u32)]) {
        let mut table = MBRHeader::new([1, 2, 3, 4]);
        for (index, (sys, starting_lba, sectors)) in partitions.iter().enumerate() {
            *table.get_mut(index + 1).unwrap() = MBRPartitionEntry {
                sys: *sys,
                starting_lba: *starting_lba,
                sectors: *sectors,
                ..MBRPartitionEntry::empty()
            };
        }
        self.blocks.insert(0, Aligned(table.to_bytes().unwrap()));
    }

    pub fn format_fat32(&mut self, start: u32, sectors: u32) {
        block_on(async {
            let mut partition = self.partition(start, sectors).await;
            let options = FormatVolumeOptions::new().fat_type(FatType::Fat32);
            format_volume(&mut partition, options).await.unwrap();
            partition.flush().await.unwrap();
        });
    }

    async fn partition(
        &mut self,
        start: u32,
        sectors: u32,
    ) -> StreamSlice<BufStream<&mut Self, BLOCK_LEN>> {
        let to_bytes = |block: u32| u64::from(block) * BLOCK_LEN as u64;
        StreamSlice::new(
            BufStream::new(self),
            to_bytes(start),
            to_bytes(start + sectors),
        )
        .await
        .unwrap()
    }

    fn boot_sector_flags(&mut self) -> &mut u8 {
        const FAT32_FLAGS_OFFSET: usize = 0x41;
        let (start, _) = self.first_fat32_partition();
        &mut self.blocks.get_mut(&start).unwrap()[FAT32_FLAGS_OFFSET]
    }

    pub fn is_dirty(&mut self) -> bool {
        *self.boot_sector_flags() & 1 != 0
    }

    pub fn mark_dirty(&mut self) {
        *self.boot_sector_flags() |= 1;
    }

    pub fn fill_up(&mut self) {
        let (start, sectors) = self.first_fat32_partition();
        block_on(async {
            let partition = self.partition(start, sectors).await;
            let volume = FileSystem::new(partition, FsOptions::new()).await.unwrap();
            let mut file = volume.root_dir().create_file("filler").await.unwrap();
            let zeros = [0; 64 * 1024];
            while file.write(&zeros).await.is_ok() {}
            file.flush().await.unwrap();
            volume.flush().await.unwrap();
        });
    }

    fn first_fat32_partition(&self) -> (u32, u32) {
        let table = MBRHeader::from_bytes(&self.blocks[&0]).unwrap();
        let (_, partition) = table.iter().find(|(_, p)| p.sys == FAT32_LBA).unwrap();
        (partition.starting_lba, partition.sectors)
    }

    pub fn write_file(&mut self, path: &str, content: &[u8]) {
        let (start, sectors) = self.first_fat32_partition();
        block_on(async {
            let partition = self.partition(start, sectors).await;
            let volume = FileSystem::new(partition, FsOptions::new()).await.unwrap();
            let root = volume.root_dir();
            for (index, _) in path.match_indices('/') {
                root.create_dir(&path[..index]).await.unwrap();
            }
            let mut file = root.create_file(path).await.unwrap();
            file.truncate().await.unwrap();
            file.write_all(content).await.unwrap();
            file.flush().await.unwrap();
            volume.flush().await.unwrap();
        });
    }

    pub fn read_file(&mut self, path: &str) -> Option<Vec<u8>> {
        let (start, sectors) = self.first_fat32_partition();
        block_on(async {
            let partition = self.partition(start, sectors).await;
            let volume = FileSystem::new(partition, FsOptions::new()).await.unwrap();
            let mut file = volume.root_dir().open_file(path).await.ok()?;
            let mut content = Vec::new();
            let mut buffer = [0; 1000];
            loop {
                match file.read(&mut buffer).await.unwrap() {
                    0 => return Some(content),
                    len => content.extend_from_slice(&buffer[..len]),
                }
            }
        })
    }
}

impl BlockDevice<BLOCK_LEN> for MemoryCard {
    type Error = Infallible;
    type Align = A4;

    async fn read(&mut self, address: u32, data: &mut [Block]) -> Result<(), Infallible> {
        for (address, block) in (address..).zip(data) {
            assert!(address < self.block_count);
            *block = self
                .blocks
                .get(&address)
                .copied()
                .unwrap_or(Aligned([0; BLOCK_LEN]));
        }
        Ok(())
    }

    async fn write(&mut self, address: u32, data: &[Block]) -> Result<(), Infallible> {
        for (address, block) in (address..).zip(data) {
            assert!(address < self.block_count);
            if block.iter().all(|byte| *byte == 0) {
                self.blocks.remove(&address);
            } else {
                self.blocks.insert(address, *block);
            }
        }
        Ok(())
    }

    async fn size(&mut self) -> Result<u64, Infallible> {
        Ok(u64::from(self.block_count) * BLOCK_LEN as u64)
    }
}
