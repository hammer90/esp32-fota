use alloc::string::String;
use core::fmt::Debug;

use embedded_fatfs::{FileSystem, OemCpConverter, ReadWriteSeek, TimeProvider};
use fota_utils::fatfs::read_chunk;
use serde::Deserialize;

const WIFI_CONFIG_FILE: &str = "config/wifi.ron";
const MAX_CONFIG_LEN: usize = 512;

#[derive(Deserialize)]
pub struct WifiConfig {
    pub ssid: String,
    pub pw: String,
}

#[derive(Debug)]
pub enum ConfigError<E: Debug> {
    SdCard(embedded_fatfs::Error<E>),
    TooLong,
    Syntax(ron::error::SpannedError),
}

pub async fn load_wifi_config<IO, TP, OCC>(
    volume: &FileSystem<IO, TP, OCC>,
) -> Result<WifiConfig, ConfigError<IO::Error>>
where
    IO: ReadWriteSeek,
    TP: TimeProvider,
    OCC: OemCpConverter,
{
    let mut content = [0; MAX_CONFIG_LEN + 1];
    let mut file = volume
        .root_dir()
        .open_file(WIFI_CONFIG_FILE)
        .await
        .map_err(ConfigError::SdCard)?;
    let len = read_chunk(&mut file, &mut content)
        .await
        .map_err(ConfigError::SdCard)?;
    if len > MAX_CONFIG_LEN {
        return Err(ConfigError::TooLong);
    }
    ron::de::from_bytes(&content[..len]).map_err(ConfigError::Syntax)
}
