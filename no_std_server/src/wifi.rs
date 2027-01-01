use embassy_executor::Spawner;
use embassy_net::{Config as NetworkConfig, DhcpConfig, Runner, Stack, StackResources};
use embassy_time::{Duration, Timer};
use esp_hal::{peripherals::WIFI, rng::Rng};
use esp_radio::wifi::{
    AuthenticationMethodConfig, Config, ControllerConfig, Interface, WifiController, WifiError,
    sta::StationConfig,
};
use log::{error, info, warn};
use no_std_server::{api::MAX_CONNECTIONS, wifi_config::WifiConfig};
use static_cell::StaticCell;

const HOSTNAME: &str = "fota-server";
const RECONNECT_DELAY: Duration = Duration::from_secs(5);
const DHCP_DNS_AND_SNTP_SOCKETS: usize = 3;
const MAX_SOCKETS: usize = MAX_CONNECTIONS + DHCP_DNS_AND_SNTP_SOCKETS;

pub fn start(spawner: Spawner, wifi: WIFI<'static>, config: &WifiConfig) -> Option<Stack<'static>> {
    let controller = new_controller(wifi, config)
        .inspect_err(|e| error!("failed to configure the WiFi: {:?}", e))
        .ok()?;

    let mut dhcp_config = DhcpConfig::default();
    dhcp_config.hostname = HOSTNAME.try_into().ok();
    let random = Rng::new();
    let seed = u64::from(random.random()) << 32 | u64::from(random.random());
    static RESOURCES: StaticCell<StackResources<MAX_SOCKETS>> = StaticCell::new();
    let (stack, runner) = embassy_net::new(
        Interface::station(),
        NetworkConfig::dhcpv4(dhcp_config),
        RESOURCES.init(StackResources::new()),
        seed,
    );

    info!("connecting to {}", config.ssid);
    spawner.spawn(
        run_network(runner)
            .inspect_err(|e| error!("failed to spawn the network: {:?}", e))
            .ok()?,
    );
    spawner.spawn(
        stay_connected(controller)
            .inspect_err(|e| error!("failed to spawn the WiFi: {:?}", e))
            .ok()?,
    );
    Some(stack)
}

fn new_controller(
    wifi: WIFI<'static>,
    config: &WifiConfig,
) -> Result<WifiController<'static>, WifiError> {
    let authentication = if config.pw.is_empty() {
        AuthenticationMethodConfig::Open
    } else {
        AuthenticationMethodConfig::Wpa2Personal(config.pw.as_str().try_into()?)
    };
    let station = StationConfig::default()
        .with_ssid(config.ssid.as_str().try_into()?)
        .with_authentication(authentication);
    WifiController::new(
        wifi,
        ControllerConfig::default().with_initial_config(Config::Station(station)),
    )
}

#[embassy_executor::task]
async fn run_network(mut runner: Runner<'static, Interface>) -> ! {
    runner.run().await
}

#[embassy_executor::task]
async fn stay_connected(mut controller: WifiController<'static>) -> ! {
    loop {
        match controller.connect_async().await {
            Ok(connected) => {
                info!("WiFi connected, channel: {}", connected.channel);
                let disconnected = controller.wait_for_disconnect_async().await;
                warn!("WiFi disconnected: {:?}", disconnected);
            }
            Err(e) => warn!("failed to connect the WiFi: {:?}", e),
        }
        Timer::after(RECONNECT_DELAY).await;
    }
}
