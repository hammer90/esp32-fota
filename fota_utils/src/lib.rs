use std::{
    fs::{read_to_string, write, OpenOptions},
    io::Read,
};

use log::{error, info};
use sha2::{Digest, Sha256};

pub fn fota_base_dir() -> String {
    "/sd/firmware".to_owned()
}

pub fn fota_versions_dir() -> String {
    format!("{}/versions", fota_base_dir())
}

pub fn fota_filename(version: &str) -> String {
    format!("{}/{}", fota_versions_dir(), version)
}

pub fn get_current_version() -> Result<String, FotaImageError> {
    Ok(read_to_string(format!("{}/current", fota_base_dir()))?
        .trim()
        .to_owned())
}

pub fn get_target_version() -> Result<String, FotaImageError> {
    Ok(read_to_string(format!("{}/target", fota_base_dir()))?
        .trim()
        .to_owned())
}

pub fn set_target_version(version: &str) -> Result<(), FotaImageError> {
    write(format!("{}/target", fota_base_dir()), version)?;
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
pub enum FotaImageError {
    Io(std::io::ErrorKind),
    TooShort,
    InvalidHash,
}

impl std::fmt::Display for FotaImageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}", self)
    }
}

impl std::error::Error for FotaImageError {}

impl From<std::io::Error> for FotaImageError {
    fn from(value: std::io::Error) -> Self {
        Self::Io(value.kind())
    }
}

#[cfg(feature = "async")]
pub async fn verify_image_async(version: &str) -> Result<(), FotaImageError> {
    use tokio::{fs::File, io::AsyncReadExt};

    let mut file = File::open(fota_filename(version)).await?;
    let len = file.metadata().await?.len();

    const BLOCK_LEN: u64 = 4096;
    let mut buf = [0; BLOCK_LEN as usize];

    let app_len = len - 32; // last 256 bit of app image are the hash
    let mut hasher = Sha256::new();
    let count = app_len / BLOCK_LEN;
    let reminder = app_len % BLOCK_LEN;

    for _ in 0..count {
        file.read_exact(&mut buf).await?;
        hasher.update(&buf);
    }

    let mut slice = &mut buf[0..reminder as usize];
    file.read_exact(&mut slice).await?;
    hasher.update(&slice);

    let cal_hash = hasher.finalize();
    let mut actual_hash = [0; 32];
    file.read_exact(&mut actual_hash).await?;

    for i in 0..32 {
        if cal_hash[i] != actual_hash[i] {
            error!("hashes are different, {:?} != {:?}", cal_hash, actual_hash);
            return Err(FotaImageError::InvalidHash);
        }
    }

    info!("image {} is valid", version);
    Ok(())
}

#[cfg(feature = "async")]
pub async fn verify_image_async_read(
    reader: &mut (dyn tokio::io::AsyncRead + Unpin + Send),
) -> Result<(), FotaImageError> {
    use tokio::io::AsyncReadExt;

    const BLOCK_LEN: usize = 4096;
    const TAIL_LEN: usize = 32;
    let mut buf = [0; BLOCK_LEN];
    let mut tail = [0; TAIL_LEN];
    let mut first_block = true;
    let mut hasher = Sha256::new();

    loop {
        let len = reader.read(&mut buf).await?;
        if first_block {
            if len < TAIL_LEN {
                return Err(FotaImageError::TooShort);
            }
            first_block = false;
            tail.clone_from_slice(&buf[len - TAIL_LEN..len]);
            hasher.update(&buf[..len - TAIL_LEN]);
        } else {
            // other blocks
            if len == 0 {
                // last block
                break;
            }
            if len < TAIL_LEN {
                // possible last block
                hasher.update(&tail[..len]);
                tail.rotate_left(len);
                (&mut tail[TAIL_LEN - len..]).copy_from_slice(&buf[0..len]);
            } else {
                hasher.update(&tail);
                tail.clone_from_slice(&buf[len - TAIL_LEN..len]);
                hasher.update(&buf[..len - TAIL_LEN]);
            }
        }
    }

    let cal_hash = hasher.finalize();
    for i in 0..TAIL_LEN {
        if cal_hash[i] != tail[i] {
            error!("hashes are different, {:#x} != {:?}", cal_hash, tail);
            return Err(FotaImageError::InvalidHash);
        }
    }

    info!("image is valid");
    Ok(())
}

pub fn verify_image(version: &str) -> Result<(), FotaImageError> {
    let mut file = OpenOptions::new().read(true).open(fota_filename(version))?;
    let len = file.metadata()?.len();

    const BLOCK_LEN: u64 = 4096;
    let mut buf = [0; BLOCK_LEN as usize];

    let app_len = len - 32; // last 256 bit of app image are the hash
    let mut hasher = Sha256::new();
    let count = app_len / BLOCK_LEN;
    let reminder = app_len % BLOCK_LEN;

    for _ in 0..count {
        file.read_exact(&mut buf)?;
        hasher.update(&buf);
    }

    let mut slice = &mut buf[0..reminder as usize];
    file.read_exact(&mut slice)?;
    hasher.update(&slice);

    let cal_hash = hasher.finalize();
    let mut actual_hash = [0; 32];
    file.read_exact(&mut actual_hash)?;

    for i in 0..32 {
        if cal_hash[i] != actual_hash[i] {
            error!("hashes are different, {:?} != {:?}", cal_hash, actual_hash);
            return Err(FotaImageError::InvalidHash);
        }
    }

    info!("image {} is valid", version);
    Ok(())
}

pub fn verify_image_read(reader: &mut dyn Read) -> Result<(), FotaImageError> {
    const BLOCK_LEN: usize = 4096;
    const TAIL_LEN: usize = 32;
    let mut buf = [0; BLOCK_LEN];
    let mut tail = [0; TAIL_LEN];
    let mut first_block = true;
    let mut hasher = Sha256::new();

    loop {
        let len = reader.read(&mut buf)?;
        if first_block {
            if len < TAIL_LEN {
                return Err(FotaImageError::TooShort);
            }
            first_block = false;
            tail.clone_from_slice(&buf[len - TAIL_LEN..len]);
            hasher.update(&buf[..len - TAIL_LEN]);
        } else {
            // other blocks
            if len == 0 {
                // last block
                break;
            }
            if len < TAIL_LEN {
                // possible last block
                hasher.update(&tail[..len]);
                tail.rotate_left(len);
                (&mut tail[TAIL_LEN - len..]).copy_from_slice(&buf[0..len]);
            } else {
                hasher.update(&tail);
                tail.clone_from_slice(&buf[len - TAIL_LEN..len]);
                hasher.update(&buf[..len - TAIL_LEN]);
            }
        }
    }

    let cal_hash = hasher.finalize();
    for i in 0..TAIL_LEN {
        if cal_hash[i] != tail[i] {
            error!("hashes are different, {:#x} != {:?}", cal_hash, tail);
            return Err(FotaImageError::InvalidHash);
        }
    }

    info!("image is valid");
    Ok(())
}
