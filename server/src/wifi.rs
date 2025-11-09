use std::{fs::read_to_string, str::FromStr};

use anyhow::Result;
use embedded_svc::{
    ipv4::{
        ClientConfiguration as IpClientConfiguration, Configuration as IpConfiguration,
        DHCPClientSettings,
    },
    wifi::ClientConfiguration as WifiClientConfiguration,
};
use esp_idf_svc::{
    eventloop::EspSystemEventLoop,
    hal::peripheral,
    netif::{EspNetif, NetifConfiguration, NetifStack},
    wifi::{self, BlockingWifi, EspWifi, WifiDriver},
};
use log::info;
use serde::{Deserialize, Serialize};

#[derive(Debug, Deserialize, Serialize)]
struct WifiConfig {
    ssid: String,
    pw: String,
}

fn load_wifi_config() -> Result<WifiConfig> {
    let file = read_to_string("/sd/config/wifi.ron")?;
    let config: WifiConfig = ron::from_str(&file)?;
    Ok(config)
}

pub fn wifi(
    modem: impl peripheral::Peripheral<P = esp_idf_hal::modem::Modem> + 'static,
) -> Result<BlockingWifi<EspWifi<'static>>> {
    let config = load_wifi_config()?;
    info!("{:?}", config);

    let sysloop = EspSystemEventLoop::take()?;

    let mut driver = WifiDriver::new(modem, sysloop.clone(), None)?;

    driver.set_configuration(&wifi::Configuration::Client(WifiClientConfiguration {
        ssid: heapless::String::from_str(&config.ssid).unwrap(),
        password: heapless::String::from_str(&config.pw).unwrap(),
        ..Default::default()
    }))?;

    let sta_netif = EspNetif::new_with_conf(&NetifConfiguration {
        ip_configuration: Some(IpConfiguration::Client(IpClientConfiguration::DHCP(
            DHCPClientSettings {
                hostname: Some("fota-server".try_into().unwrap()),
            },
        ))),
        ..NetifStack::Sta.default_configuration()
    })?;
    let ap_netif = EspNetif::new(NetifStack::Ap)?;

    let mut wifi = BlockingWifi::wrap(EspWifi::wrap_all(driver, sta_netif, ap_netif)?, sysloop)?;

    info!("Starting wifi...");
    wifi.start()?;

    info!("Connecting wifi...");
    wifi.connect()?;

    info!("Waiting for DHCP lease...");
    wifi.wait_netif_up()?;

    let ip_info = wifi.wifi().sta_netif().get_ip_info()?;
    info!("Wifi DHCP info: {:?}", ip_info);

    Ok(wifi)
}
