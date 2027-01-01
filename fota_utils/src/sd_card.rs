use std::{
    fs::{read_to_string, write, File},
    io::Read,
};

use log::info;

use crate::{
    paths::{CURRENT_VERSION_FILE, FIRMWARE_DIR, TARGET_VERSION_FILE, VERSIONS_DIR},
    FotaImageError, ImageVerifier, CHUNK_LEN,
};

const MOUNT_POINT: &str = "/sd";

fn mounted(path: &str) -> String {
    format!("{}/{}", MOUNT_POINT, path)
}

pub fn fota_base_dir() -> String {
    mounted(FIRMWARE_DIR)
}

pub fn fota_versions_dir() -> String {
    mounted(VERSIONS_DIR)
}

pub fn fota_filename(version: &str) -> String {
    format!("{}/{}", fota_versions_dir(), version)
}

pub fn get_current_version() -> Result<String, FotaImageError> {
    read_version(CURRENT_VERSION_FILE)
}

pub fn get_target_version() -> Result<String, FotaImageError> {
    read_version(TARGET_VERSION_FILE)
}

pub fn set_current_version(version: &str) -> Result<(), FotaImageError> {
    Ok(write(mounted(CURRENT_VERSION_FILE), version)?)
}

pub fn set_target_version(version: &str) -> Result<(), FotaImageError> {
    Ok(write(mounted(TARGET_VERSION_FILE), version)?)
}

fn read_version(path: &str) -> Result<String, FotaImageError> {
    Ok(read_to_string(mounted(path))?.trim().to_owned())
}

#[cfg(feature = "async")]
pub async fn verify_image_async(version: &str) -> Result<(), FotaImageError> {
    let mut file = tokio::fs::File::open(fota_filename(version)).await?;
    verify_image_async_read(&mut file).await?;
    info!("image {} is valid", version);
    Ok(())
}

#[cfg(feature = "async")]
pub async fn verify_image_async_read(
    reader: &mut (dyn tokio::io::AsyncRead + Unpin + Send),
) -> Result<(), FotaImageError> {
    use tokio::io::AsyncReadExt;

    let mut buf = [0; CHUNK_LEN];
    let mut verifier = ImageVerifier::new();
    loop {
        let len = reader.read(&mut buf).await?;
        if len == 0 {
            return verifier.finish();
        }
        verifier.update(&buf[..len]);
    }
}

pub fn verify_image(version: &str) -> Result<(), FotaImageError> {
    let mut file = File::open(fota_filename(version))?;
    verify_image_read(&mut file)?;
    info!("image {} is valid", version);
    Ok(())
}

pub fn verify_image_read(reader: &mut dyn Read) -> Result<(), FotaImageError> {
    let mut buf = [0; CHUNK_LEN];
    let mut verifier = ImageVerifier::new();
    loop {
        let len = reader.read(&mut buf)?;
        if len == 0 {
            return verifier.finish();
        }
        verifier.update(&buf[..len]);
    }
}
