use core::fmt::Debug;

use aligned::{A4, Aligned};
use embedded_fatfs::{Dir, File, FileSystem, OemCpConverter, ReadWriteSeek, TimeProvider};
use embedded_hal_async::delay::DelayNs;
use embedded_io_async::{Read, Write};
use fota_utils::{FotaImageError, ImageVerifier};
use heapless::String;
use log::{info, warn};

use crate::ota_data::SECTOR_LEN;

const CURRENT_VERSION_FILE: &str = "firmware/current";
const TARGET_VERSION_FILE: &str = "firmware/target";
const VERSIONS_DIR: &str = "firmware/versions";

const MAX_VERSION_LEN: usize = 64;
const MAX_VERSION_FILE_LEN: usize = MAX_VERSION_LEN + 16;
const CHUNK_LEN: usize = SECTOR_LEN as usize;
const FLASH_WORD_LEN: usize = 4;

pub type Version = String<MAX_VERSION_LEN>;

/// The single OTA partition together with its boot selection.
pub trait FirmwareSlot {
    type Error: Debug;

    fn capacity(&self) -> u32;
    fn holds_bootable_image(&mut self) -> bool;
    fn is_last_boot_aborted(&mut self) -> Result<bool, Self::Error>;
    fn erase(&mut self, len: u32) -> Result<(), Self::Error>;
    fn write(&mut self, offset: u32, data: &[u8]) -> Result<(), Self::Error>;
    fn select_for_next_boot(&mut self) -> Result<(), Self::Error>;
}

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    AlreadyUpToDate,
    Updated,
}

#[derive(Debug)]
pub enum UpdateError<C: Debug, S: Debug> {
    SdCard(embedded_fatfs::Error<C>),
    NoTargetVersion,
    InvalidVersionFile(&'static str),
    InvalidImage(FotaImageError),
    ImageTooLarge { len: u32, capacity: u32 },
    Slot(S),
    FlashedImageNotBootable,
}

impl<C: Debug, S: Debug> From<embedded_fatfs::Error<C>> for UpdateError<C, S> {
    fn from(error: embedded_fatfs::Error<C>) -> Self {
        Self::SdCard(error)
    }
}

type UpdateResult<T, C, S> = Result<T, UpdateError<C, S>>;

pub async fn boot_target_version<IO, TP, OCC, S>(
    volume: &FileSystem<IO, TP, OCC>,
    slot: &mut S,
    delay: &mut impl DelayNs,
) -> UpdateResult<Outcome, IO::Error, S::Error>
where
    IO: ReadWriteSeek,
    TP: TimeProvider,
    OCC: OemCpConverter,
    S: FirmwareSlot,
{
    let result = install_if_needed(&volume.root_dir(), slot, delay).await;
    volume.flush().await?;
    result
}

async fn install_if_needed<IO, TP, OCC, S>(
    root: &Dir<'_, IO, TP, OCC>,
    slot: &mut S,
    delay: &mut impl DelayNs,
) -> UpdateResult<Outcome, IO::Error, S::Error>
where
    IO: ReadWriteSeek,
    TP: TimeProvider,
    OCC: OemCpConverter,
    S: FirmwareSlot,
{
    let current_version = read_version(root, CURRENT_VERSION_FILE).await?;
    info!("current version: {:?}", current_version);
    let target_version = read_version(root, TARGET_VERSION_FILE)
        .await?
        .ok_or(UpdateError::NoTargetVersion)?;
    info!("target version: {}", target_version);

    if current_version.as_ref() == Some(&target_version) {
        if slot.holds_bootable_image() {
            info!("versions are equal, nothing to do");
            if slot.is_last_boot_aborted().map_err(UpdateError::Slot)? {
                info!("no version update but last failed, waiting 60s");
                delay.delay_ms(60_000).await;
            }
            slot.select_for_next_boot().map_err(UpdateError::Slot)?;
            return Ok(Outcome::AlreadyUpToDate);
        }
        warn!("versions are equal, but the flashed image is broken");
    }

    install(root, &target_version, slot).await?;
    write_current_version(root, &target_version).await?;
    Ok(Outcome::Updated)
}

async fn install<IO, TP, OCC, S>(
    root: &Dir<'_, IO, TP, OCC>,
    version: &Version,
    slot: &mut S,
) -> UpdateResult<(), IO::Error, S::Error>
where
    IO: ReadWriteSeek,
    TP: TimeProvider,
    OCC: OemCpConverter,
    S: FirmwareSlot,
{
    let versions = root.open_dir(VERSIONS_DIR).await?;
    let mut chunk = Aligned::<A4, _>([0; CHUNK_LEN]);

    info!("verifying image {}", version);
    let mut image = versions.open_file(version).await?;
    let mut verifier = ImageVerifier::new();
    let mut image_len = 0;
    loop {
        let len = read_chunk(&mut image, &mut chunk[..]).await?;
        if len == 0 {
            break;
        }
        verifier.update(&chunk[..len]);
        image_len += len as u32;
    }
    verifier.finish().map_err(UpdateError::InvalidImage)?;

    let capacity = slot.capacity();
    if image_len > capacity {
        return Err(UpdateError::ImageTooLarge {
            len: image_len,
            capacity,
        });
    }

    info!("start flashing, image size: {}", image_len);
    slot.erase(image_len).map_err(UpdateError::Slot)?;
    let mut image = versions.open_file(version).await?;
    let mut offset = 0;
    while offset < image_len {
        let len = read_chunk(&mut image, &mut chunk[..]).await?;
        if len == 0 {
            return Err(embedded_fatfs::Error::UnexpectedEof.into());
        }
        let padded_len = len.next_multiple_of(FLASH_WORD_LEN);
        chunk[len..padded_len].fill(0xFF);
        slot.write(offset, &chunk[..padded_len])
            .map_err(UpdateError::Slot)?;
        offset += len as u32;
    }

    info!("finished flashing, verifying flash");
    if !slot.holds_bootable_image() {
        return Err(UpdateError::FlashedImageNotBootable);
    }
    slot.select_for_next_boot().map_err(UpdateError::Slot)
}

async fn read_chunk<IO, TP, OCC>(
    file: &mut File<'_, IO, TP, OCC>,
    chunk: &mut [u8],
) -> Result<usize, embedded_fatfs::Error<IO::Error>>
where
    IO: ReadWriteSeek,
    TP: TimeProvider,
    OCC: OemCpConverter,
{
    let mut filled = 0;
    while filled < chunk.len() {
        let len = file.read(&mut chunk[filled..]).await?;
        if len == 0 {
            break;
        }
        filled += len;
    }
    Ok(filled)
}

async fn read_version<IO, TP, OCC, S>(
    root: &Dir<'_, IO, TP, OCC>,
    path: &'static str,
) -> UpdateResult<Option<Version>, IO::Error, S>
where
    IO: ReadWriteSeek,
    TP: TimeProvider,
    OCC: OemCpConverter,
    S: Debug,
{
    let mut file = match root.open_file(path).await {
        Err(embedded_fatfs::Error::NotFound) => return Ok(None),
        file => file?,
    };
    let mut content = [0; MAX_VERSION_FILE_LEN];
    let len = read_chunk(&mut file, &mut content).await?;
    let version = core::str::from_utf8(&content[..len])
        .map_err(|_| UpdateError::InvalidVersionFile(path))?
        .trim();
    if version.is_empty() {
        return Ok(None);
    }
    Version::try_from(version)
        .map(Some)
        .map_err(|_| UpdateError::InvalidVersionFile(path))
}

async fn write_current_version<IO, TP, OCC>(
    root: &Dir<'_, IO, TP, OCC>,
    version: &Version,
) -> Result<(), embedded_fatfs::Error<IO::Error>>
where
    IO: ReadWriteSeek,
    TP: TimeProvider,
    OCC: OemCpConverter,
{
    info!("updating current version");
    let mut file = root.create_file(CURRENT_VERSION_FILE).await?;
    file.truncate().await?;
    file.write_all(version.as_bytes()).await?;
    file.flush().await
}
