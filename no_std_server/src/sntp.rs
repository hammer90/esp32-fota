use core::net::{IpAddr, SocketAddr};

use embassy_net::{
    Stack, dns,
    udp::{self, PacketMetadata, UdpSocket},
};
use embassy_time::{Duration, TimeoutError, Timer, with_timeout};
use log::{info, warn};
use no_std_server::clock::Clock;
use sntpc::NtpContext;
use sntpc_net_embassy::UdpSocketWrapper;
use sntpc_time_embassy::EmbassyTimestampGenerator;

const SERVER: &str = "pool.ntp.org";
const SERVER_PORT: u16 = 123;
const ANY_LOCAL_PORT: u16 = 0;
const RESPONSE_TIMEOUT: Duration = Duration::from_secs(5);
const RETRY_DELAY: Duration = Duration::from_secs(30);
const SYNCHRONIZATION_INTERVAL: Duration = Duration::from_secs(3600);
const MAX_PACKET_LEN: usize = 128;

#[derive(Debug)]
enum SntpError {
    #[expect(dead_code, reason = "only printed")]
    Dns(dns::Error),
    UnknownServer,
    #[expect(dead_code, reason = "only printed")]
    Socket(udp::BindError),
    Timeout,
    #[expect(dead_code, reason = "only printed")]
    Response(sntpc::Error),
}

impl From<TimeoutError> for SntpError {
    fn from(_: TimeoutError) -> Self {
        Self::Timeout
    }
}

pub async fn keep_synchronized(stack: Stack<'_>, clock: &Clock) -> ! {
    loop {
        match request_unix_seconds(stack).await {
            Ok(unix_seconds) => {
                clock.synchronize(unix_seconds);
                info!("SNTP time: {:?}", clock.now());
                Timer::after(SYNCHRONIZATION_INTERVAL).await;
            }
            Err(e) => {
                warn!("failed to synchronize the time: {:?}", e);
                Timer::after(RETRY_DELAY).await;
            }
        }
    }
}

async fn request_unix_seconds(stack: Stack<'_>) -> Result<u64, SntpError> {
    let addresses = stack
        .dns_query(SERVER, dns::DnsQueryType::A)
        .await
        .map_err(SntpError::Dns)?;
    let address = *addresses.first().ok_or(SntpError::UnknownServer)?;

    let mut rx_metadata = [PacketMetadata::EMPTY; 1];
    let mut rx_buffer = [0; MAX_PACKET_LEN];
    let mut tx_metadata = [PacketMetadata::EMPTY; 1];
    let mut tx_buffer = [0; MAX_PACKET_LEN];
    let mut socket = UdpSocket::new(
        stack,
        &mut rx_metadata,
        &mut rx_buffer,
        &mut tx_metadata,
        &mut tx_buffer,
    );
    socket.bind(ANY_LOCAL_PORT).map_err(SntpError::Socket)?;

    let socket = UdpSocketWrapper::from(socket);
    let server = SocketAddr::new(IpAddr::from(address), SERVER_PORT);
    let context = NtpContext::new(EmbassyTimestampGenerator::default());
    with_timeout(RESPONSE_TIMEOUT, sntpc::get_time(server, &socket, context))
        .await?
        .map(|time| time.sec())
        .map_err(SntpError::Response)
}
