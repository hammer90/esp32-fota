//! The firmware directory of SD cards accessed with `embedded-fatfs`.

use core::fmt::Debug;

use aligned::{Aligned, A4};
use embedded_fatfs::{Dir, File, OemCpConverter, ReadWriteSeek, TimeProvider};
use embedded_io_async::{Read, Write};
use heapless::String;

use crate::{FotaImageError, ImageVerifier, CHUNK_LEN};

pub const MAX_VERSION_LEN: usize = 64;

pub type Version = String<MAX_VERSION_LEN>;

#[derive(Debug)]
pub enum ImageError<E: Debug> {
    SdCard(embedded_fatfs::Error<E>),
    Invalid(FotaImageError),
}

impl<E: Debug> From<embedded_fatfs::Error<E>> for ImageError<E> {
    fn from(error: embedded_fatfs::Error<E>) -> Self {
        Self::SdCard(error)
    }
}

/// Returns the length of the image if it is valid.
pub async fn verify_image<IO, TP, OCC>(
    versions: &Dir<'_, IO, TP, OCC>,
    version: &Version,
) -> Result<u32, ImageError<IO::Error>>
where
    IO: ReadWriteSeek,
    TP: TimeProvider,
    OCC: OemCpConverter,
{
    let mut chunk = Aligned::<A4, _>([0; CHUNK_LEN]);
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
    verifier.finish().map_err(ImageError::Invalid)?;
    Ok(image_len)
}

pub async fn read_chunk<IO, TP, OCC>(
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

pub async fn write_version<IO, TP, OCC>(
    root: &Dir<'_, IO, TP, OCC>,
    path: &str,
    version: &Version,
) -> Result<(), embedded_fatfs::Error<IO::Error>>
where
    IO: ReadWriteSeek,
    TP: TimeProvider,
    OCC: OemCpConverter,
{
    let mut file = root.create_file(path).await?;
    file.truncate().await?;
    file.write_all(version.as_bytes()).await?;
    file.flush().await
}
