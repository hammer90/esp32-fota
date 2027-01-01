#![recursion_limit = "256"]

use std::future::Future;

use block_device_driver::BlockDevice;
use embassy_futures::select::{Either, select};
use embedded_storage_inmemory::MemFlash;
use fota_utils::ota_data::{OTA_DATA_LEN, SECTOR_LEN, select_ota_partition};
use no_std_sdcard::{mount_first_fat32_partition, simulated::MemoryCard};
use no_std_server::{api::Api, clock::Clock};
use picoserve::{Config, Server};
use sha2::{Digest, Sha256};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
};

const VALID_IMAGE: &[u8] = include_bytes!("../../fota_utils/tests/assets/fourbytes.bin");
const INVALID_IMAGE: &[u8] = include_bytes!("../../fota_utils/tests/assets/invalid.bin");
const LONG_VERSION: &str = "v1.2.3-17-gabcdef0_Some-Feature.bin";

const OTA_DATA_OFFSET: u32 = SECTOR_LEN;
const FLASH_LEN: usize = (OTA_DATA_OFFSET + OTA_DATA_LEN) as usize;
const STATE_OFFSET: usize = OTA_DATA_OFFSET as usize + 24;
const STATE_VALID: u8 = 2;

type MemoryFlash = MemFlash<FLASH_LEN, { SECTOR_LEN as usize }, 4>;
type TestApi<'a> = Api<&'a mut MemoryCard, &'a Clock, &'a mut MemoryFlash>;

struct Device {
    card: MemoryCard,
    flash: MemoryFlash,
    clock: Clock,
}

impl Device {
    fn new() -> Self {
        let mut card = MemoryCard::with_fat32_partition(32);
        card.write_file("firmware/target", b"v1-before-the-update");
        card.write_file("firmware/versions/v1", VALID_IMAGE);
        let mut flash = MemoryFlash::new(0xFF);
        select_ota_partition(&mut flash, OTA_DATA_OFFSET).unwrap();
        Self {
            card,
            flash,
            clock: Clock::default(),
        }
    }

    fn run<T>(&mut self, client: impl AsyncFnOnce(u16, &TestApi<'_>) -> T) -> T {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let volume = mount_first_fat32_partition(&mut self.card, &self.clock)
                .await
                .unwrap();
            let api = Api::new(volume, &mut self.flash, OTA_DATA_OFFSET);
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let port = listener.local_addr().unwrap().port();
            let connections = async {
                let serve = || serve_connections(&listener, &api);
                tokio::join!(serve(), serve(), serve());
            };
            match select(connections, client(port, &api)).await {
                Either::First(()) => panic!("the server stopped"),
                Either::Second(result) => result,
            }
        })
    }

    fn request(&mut self, method: &str, path: &str, body: &[u8]) -> Response {
        self.run(async |port, _| send(port, &request(method, path, body)).await)
    }

    fn is_loader_selected(&self) -> bool {
        self.flash.mem.iter().all(|byte| *byte == 0xFF)
    }

    fn target_version(&mut self) -> String {
        String::from_utf8(self.card.read_file("firmware/target").unwrap()).unwrap()
    }
}

async fn serve_connections<D>(listener: &TcpListener, api: &Api<D, &Clock, &mut MemoryFlash>)
where
    D: BlockDevice<512>,
{
    let router = api.router();
    let config = Config::default();
    let mut buffer = [0; 2048];
    loop {
        let (stream, _) = listener.accept().await.unwrap();
        // Disconnecting clients are part of the tests
        _ = Server::new_tokio(&router, &config, &mut buffer)
            .serve(stream)
            .await;
    }
}

#[derive(Debug)]
struct Response {
    status: u16,
    headers: String,
    body: String,
}

fn request(method: &str, path: &str, body: &[u8]) -> Vec<u8> {
    let content_length = body.len();
    let mut request = format!(
        "{method} {path} HTTP/1.1\r\nHost: test\r\nContent-Length: {content_length}\r\n\r\n"
    )
    .into_bytes();
    request.extend_from_slice(body);
    request
}

async fn send(port: u16, request: &[u8]) -> Response {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    stream.write_all(request).await.unwrap();
    receive(stream).await
}

async fn receive(mut stream: TcpStream) -> Response {
    let mut response = String::new();
    stream.read_to_string(&mut response).await.unwrap();
    let (headers, body) = response.split_once("\r\n\r\n").unwrap();
    Response {
        status: headers.split(' ').nth(1).unwrap().parse().unwrap(),
        headers: headers.to_owned(),
        body: body.to_owned(),
    }
}

fn large_image() -> Vec<u8> {
    let mut image: Vec<u8> = (0..1_000_001_u32)
        .map(|i| (i.wrapping_mul(i) >> 7) as u8)
        .collect();
    let hash = Sha256::digest(&image);
    image.extend_from_slice(&hash);
    image
}

async fn is_pending(future: impl Future) -> bool {
    matches!(
        select(future, std::future::ready(())).await,
        Either::Second(())
    )
}

#[test]
fn info_describes_the_build() {
    let response = Device::new().request("GET", "/info", b"");

    assert_eq!(response.status, 200);
    assert!(response.headers.contains("application/json"));
    assert!(response.body.contains(r#""package":"no_std_server""#));
    assert!(response.body.contains(r#""git_sha":""#));
    assert!(response.body.contains(r#""rustc_semver":"1."#));
}

#[test]
fn versions_are_listed_without_directories() {
    let mut device = Device::new();
    device
        .card
        .write_file(&format!("firmware/versions/{LONG_VERSION}"), VALID_IMAGE);
    device
        .card
        .write_file("firmware/versions/directory/nested", VALID_IMAGE);

    let response = device.request("GET", "/firmware", b"");

    assert_eq!(response.status, 200);
    assert_eq!(response.body, format!(r#"["v1","{LONG_VERSION}"]"#));
}

#[test]
fn missing_versions_directory_is_reported() {
    let mut device = Device::new();
    device.card = MemoryCard::with_fat32_partition(32);

    assert_eq!(device.request("GET", "/firmware", b"").status, 500);
    let upload = device.request("POST", "/firmware/v2", VALID_IMAGE);
    assert_eq!(upload.status, 500);
}

#[test]
fn uploaded_image_is_stored() {
    let mut device = Device::new();
    let image = large_image();

    let response = device.request("POST", &format!("/firmware/{LONG_VERSION}"), &image);

    assert_eq!((response.status, response.body.as_str()), (204, ""));
    let stored = device
        .card
        .read_file(&format!("firmware/versions/{LONG_VERSION}"));
    assert!(stored.unwrap() == image);
    assert!(!device.card.is_dirty());
    assert_eq!(device.target_version(), "v1-before-the-update");
    assert!(!device.is_loader_selected());
}

#[test]
fn shorter_image_replaces_the_whole_file() {
    let mut device = Device::new();
    device
        .card
        .write_file("firmware/versions/v2", &large_image());

    let response = device.request("POST", "/firmware/v2", VALID_IMAGE);

    assert_eq!(response.status, 204);
    let stored = device.card.read_file("firmware/versions/v2").unwrap();
    assert_eq!(stored, VALID_IMAGE);
}

#[test]
fn invalid_image_is_reported() {
    let response = Device::new().request("POST", "/firmware/v2", INVALID_IMAGE);

    assert_eq!(response.status, 400);
    assert!(response.body.contains("InvalidHash"), "{}", response.body);
}

#[test]
fn interrupted_upload_is_reported_and_leaves_a_clean_card() {
    let mut device = Device::new();
    let mut upload = request("POST", "/firmware/v2", &large_image());
    upload.truncate(upload.len() / 2);

    let response = device.run(async |port, _| {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        stream.write_all(&upload).await.unwrap();
        stream.shutdown().await.unwrap();
        receive(stream).await
    });

    assert_eq!(response.status, 400);
    assert!(
        response.body.contains("of 1000033 bytes"),
        "{}",
        response.body
    );
    assert!(!device.card.is_dirty());
}

#[test]
fn upload_without_content_length_keeps_the_existing_image() {
    let mut device = Device::new();

    let response = device
        .run(async |port, _| send(port, b"POST /firmware/v1 HTTP/1.1\r\nHost: test\r\n\r\n").await);

    assert_eq!(response.status, 411);
    let stored = device.card.read_file("firmware/versions/v1").unwrap();
    assert_eq!(stored, VALID_IMAGE);
}

#[test]
fn versions_which_are_no_file_names_are_rejected() {
    let too_long = "v".repeat(65);
    for version in ["..", ".", "a%2Fb", "a%5Cb", "%20v2", &too_long] {
        let mut device = Device::new();

        let upload = device.request("POST", &format!("/firmware/{version}"), VALID_IMAGE);
        let activate = device.request("POST", &format!("/firmware/{version}/activate"), b"");

        assert_eq!((upload.status, activate.status), (400, 400), "{version}");
        assert!(!device.is_loader_selected());
    }
}

#[test]
fn activated_image_is_flashed_by_the_loader_after_a_restart() {
    let mut device = Device::new();

    let status = device.run(async |port, api| {
        assert!(is_pending(api.restart_requested()).await);
        let response = send(port, &request("POST", "/firmware/v1/activate", b"")).await;
        api.restart_requested().await;
        response.status
    });

    assert_eq!(status, 204);
    assert_eq!(device.target_version(), "v1");
    assert!(device.is_loader_selected());
    assert!(!device.card.is_dirty());
}

#[test]
fn broken_or_missing_image_is_not_activated() {
    for version in ["broken", "missing"] {
        let mut device = Device::new();
        device
            .card
            .write_file("firmware/versions/broken", INVALID_IMAGE);

        let status = device.run(async |port, api| {
            let path = format!("/firmware/{version}/activate");
            let response = send(port, &request("POST", &path, b"")).await;
            assert!(is_pending(api.restart_requested()).await);
            response.status
        });

        assert_eq!(status, 500);
        assert_eq!(device.target_version(), "v1-before-the-update");
        assert!(!device.is_loader_selected());
    }
}

#[test]
fn restart_is_requested_for_all_connections() {
    let mut device = Device::new();

    let status = device.run(async |port, api| {
        let response = send(port, &request("POST", "/restart", b"")).await;
        api.restart_requested().await;
        api.restart_requested().await;
        response.status
    });

    assert_eq!(status, 204);
    assert!(!device.is_loader_selected());
}

#[test]
fn unknown_paths_and_methods_are_rejected() {
    let mut device = Device::new();

    assert_eq!(device.request("GET", "/unknown", b"").status, 404);
    assert_eq!(device.request("GET", "/restart", b"").status, 405);
}

#[test]
fn versions_can_be_listed_during_an_upload() {
    let mut device = Device::new();
    let upload = request("POST", "/firmware/v2", &large_image());
    let (first_half, second_half) = upload.split_at(upload.len() / 2);

    let (info, list, upload) = device.run(async |port, _| {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        stream.write_all(first_half).await.unwrap();
        let info = send(port, &request("GET", "/info", b"")).await;
        let list_request = request("GET", "/firmware", b"");
        let upload = async {
            stream.write_all(second_half).await.unwrap();
            receive(stream).await
        };
        let (list, upload) = tokio::join!(send(port, &list_request), upload);
        (info, list, upload)
    });

    assert_eq!((info.status, list.status, upload.status), (200, 200, 204));
    assert_eq!(list.body, r#"["v1","v2"]"#);
}

#[test]
fn running_image_is_confirmed_once() {
    let mut device = Device::new();
    device.flash.mem[STATE_OFFSET] = 1;

    device.run(async |_, api| {
        assert!(api.confirm_running_image().unwrap());
        assert!(!api.confirm_running_image().unwrap());
    });

    assert_eq!(device.flash.mem[STATE_OFFSET], STATE_VALID);
}
