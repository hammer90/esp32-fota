use embassy_futures::block_on;
use embedded_fatfs::NullTimeProvider;
use no_std_sdcard::{mount_first_fat32_partition, simulated::MemoryCard};
use no_std_server::wifi_config::{ConfigError, WifiConfig, load_wifi_config};

fn load(content: Option<&[u8]>) -> Result<WifiConfig, String> {
    let mut card = MemoryCard::with_fat32_partition(32);
    if let Some(content) = content {
        card.write_file("config/wifi.ron", content);
    }
    block_on(async {
        let volume = mount_first_fat32_partition(card, NullTimeProvider::new())
            .await
            .unwrap();
        load_wifi_config(&volume).await.map_err(|e| match e {
            ConfigError::SdCard(embedded_fatfs::Error::NotFound) => "not found".into(),
            ConfigError::SdCard(other) => format!("{other:?}"),
            ConfigError::TooLong => "too long".into(),
            ConfigError::Syntax(_) => "syntax".into(),
        })
    })
}

#[test]
fn config_of_the_esp_idf_servers_is_supported() {
    let config = load(Some(
        b"(\n    ssid: \"My WiFi\",\n    pw: \"pass\\\"word\",\n)\n",
    ))
    .unwrap();

    assert_eq!(config.ssid, "My WiFi");
    assert_eq!(config.pw, "pass\"word");
}

#[test]
fn unusable_configs_are_reported() {
    assert_eq!(load(None).err().unwrap(), "not found");
    assert_eq!(load(Some(b"(ssid: \"a\")")).err().unwrap(), "syntax");
    assert_eq!(load(Some(&[b' '; 513])).err().unwrap(), "too long");
}
