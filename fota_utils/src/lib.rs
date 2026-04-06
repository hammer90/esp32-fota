use std::{
    fs::{read_to_string, write, OpenOptions},
    io::Read,
};

use anyhow::{bail, Result};
use log::{error, info};
use sha2::{Digest, Sha256};

pub fn fota_filename(version: &str) -> String {
    format!("/sd/firmware/versions/{}", version)
}

pub fn get_current_version() -> Result<String> {
    Ok(read_to_string("/sd/firmware/current")?.trim().to_owned())
}

pub fn get_target_version() -> Result<String> {
    Ok(read_to_string("/sd/firmware/target")?.trim().to_owned())
}

pub fn set_target_version(version: &str) -> Result<()> {
    write("/sd/firmware/target", version)?;
    Ok(())
}

#[cfg(feature = "async")]
pub async fn verify_image_async(version: &str) -> Result<()> {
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
            bail!("corrupt image");
        }
    }

    info!("image {} is valid", version);
    Ok(())
}

#[cfg(feature = "async")]
pub async fn verify_image_async_read(
    reader: &mut (dyn tokio::io::AsyncRead + Unpin),
) -> Result<()> {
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
                bail!("File to short");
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
            bail!("corrupt image");
        }
    }

    info!("image is valid");
    Ok(())
}

pub fn verify_image(version: &str) -> Result<()> {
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
            bail!("corrupt image");
        }
    }

    info!("image {} is valid", version);
    Ok(())
}

pub fn verify_image_read(reader: &mut dyn Read) -> Result<()> {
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
                bail!("File to short");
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
            bail!("corrupt image");
        }
    }

    info!("image is valid");
    Ok(())
}
