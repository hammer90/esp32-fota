use std::{
    fs::{read_to_string, write, File},
    io::Read,
};

use log::info;

use crate::{FotaImageError, ImageVerifier};

const BLOCK_LEN: usize = 4096;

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

    let mut buf = [0; BLOCK_LEN];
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
    let mut buf = [0; BLOCK_LEN];
    let mut verifier = ImageVerifier::new();
    loop {
        let len = reader.read(&mut buf)?;
        if len == 0 {
            return verifier.finish();
        }
        verifier.update(&buf[..len]);
    }
}
