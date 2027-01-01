use alloc::{format, string::String, vec::Vec};
use core::{cell::RefCell, fmt::Debug};

use aligned::{A4, Aligned};
use block_device_driver::BlockDevice;
use embassy_sync::{blocking_mutex::raw::NoopRawMutex, mutex::Mutex, watch::Watch};
use embassy_time::{Duration, with_timeout};
use embedded_fatfs::{Dir, File, OemCpConverter, ReadWriteSeek, TimeProvider};
use embedded_io_async::{Read, Write};
use embedded_storage::nor_flash::NorFlash;
use fota_utils::{
    CHUNK_LEN,
    fatfs::{MAX_VERSION_LEN, Version, verify_image, write_version},
    ota_data,
    paths::{TARGET_VERSION_FILE, VERSIONS_DIR},
};
use log::{info, warn};
use no_std_sdcard::{BLOCK_LEN, FatVolume};
use picoserve::{
    ResponseSent, Router,
    request::{Request, RequestBody},
    response::{IntoResponse, Json, NoContent, ResponseWriter, StatusCode},
    routing::{PathRouter, RequestHandlerService, get, parse_path_segment, post, post_service},
};
use serde::Serialize;

pub const MAX_CONNECTIONS: usize = 3;

const UPLOAD_TIMEOUT: Duration = Duration::from_secs(600);
const UPLOAD_IDLE_TIMEOUT: Duration = Duration::from_secs(10);

type ErrorResponse = (StatusCode, String);
type EmptyResponse = (StatusCode, NoContent);

const NO_CONTENT: EmptyResponse = (StatusCode::NO_CONTENT, NoContent);

#[derive(Serialize)]
struct Info {
    git_sha: &'static str,
    rustc_semver: &'static str,
    package: &'static str,
}

const INFO: Info = Info {
    git_sha: env!("VERGEN_GIT_SHA"),
    rustc_semver: env!("VERGEN_RUSTC_SEMVER"),
    package: env!("CARGO_PKG_NAME"),
};

pub struct Api<D: BlockDevice<BLOCK_LEN>, TP: TimeProvider, F: NorFlash> {
    // The file system panics if it is used while another operation is still pending
    volume: Mutex<NoopRawMutex, FatVolume<D, TP>>,
    flash: RefCell<F>,
    ota_data_offset: u32,
    restart: Watch<NoopRawMutex, (), MAX_CONNECTIONS>,
}

impl<D: BlockDevice<BLOCK_LEN>, TP: TimeProvider, F: NorFlash> Api<D, TP, F> {
    pub fn new(volume: FatVolume<D, TP>, flash: F, ota_data_offset: u32) -> Self {
        Self {
            volume: Mutex::new(volume),
            flash: RefCell::new(flash),
            ota_data_offset,
            restart: Watch::new(),
        }
    }

    pub fn router(&self) -> Router<impl PathRouter> {
        Router::new()
            .route("/info", get(async || Json(INFO)))
            .route("/firmware", get(async || self.list_versions().await))
            .route(
                ("/firmware", parse_path_segment::<String>()),
                post_service(ImageUpload { api: self }),
            )
            .route(
                ("/firmware", parse_path_segment::<String>(), "/activate"),
                post(async |version: String| self.activate_image(&version).await),
            )
            .route(
                "/restart",
                post(async || {
                    self.request_restart();
                    NO_CONTENT
                }),
            )
    }

    /// Can be awaited by every connection at the same time.
    pub async fn restart_requested(&self) {
        match self.restart.receiver() {
            Some(mut receiver) => receiver.get().await,
            None => core::future::pending().await,
        }
    }

    /// Returns false if the bootloader does not wait for a confirmation.
    pub fn confirm_running_image(&self) -> Result<bool, F::Error> {
        ota_data::confirm_running_image(&mut *self.flash.borrow_mut(), self.ota_data_offset)
    }

    fn request_restart(&self) {
        self.restart.sender().send(());
    }

    async fn list_versions(&self) -> Result<Json<Vec<String>>, ErrorResponse> {
        let volume = self.volume.lock().await;
        let mut entries = volume
            .root_dir()
            .open_dir(VERSIONS_DIR)
            .await
            .map_err(|e| internal_error("Failed to read dir", e))?
            .iter();
        let mut versions = Vec::new();
        while let Some(entry) = entries.next().await {
            let entry = entry.map_err(|e| internal_error("Failed to access entry", e))?;
            if entry.is_file() {
                versions.push(entry.file_name());
            }
        }
        Ok(Json(versions))
    }

    async fn store_image<R: Read>(
        &self,
        version: &str,
        body: RequestBody<'_, R>,
    ) -> Result<EmptyResponse, ErrorResponse> {
        let version = parse_version(version)?;
        if body.content_length() == 0 {
            return Err((
                StatusCode::LENGTH_REQUIRED,
                "The Content-Length is missing".into(),
            ));
        }

        let volume = self.volume.lock().await;
        let versions = volume
            .root_dir()
            .open_dir(VERSIONS_DIR)
            .await
            .map_err(|e| internal_error("Failed to open dir", e))?;
        let stored = write_image(&versions, &version, body).await;
        volume
            .flush()
            .await
            .map_err(|e| internal_error("Failed to flush the SD card", e))?;
        stored?;
        info!("new image written {}", version);

        verify_image(&versions, &version).await.map_err(|e| {
            (
                StatusCode::BAD_REQUEST,
                format!("Invalid image {}: {:?}", version, e),
            )
        })?;
        Ok(NO_CONTENT)
    }

    async fn activate_image(&self, version: &str) -> Result<EmptyResponse, ErrorResponse> {
        let version = parse_version(version)?;
        let volume = self.volume.lock().await;
        let root = volume.root_dir();
        let versions = root
            .open_dir(VERSIONS_DIR)
            .await
            .map_err(|e| internal_error("Failed to open dir", e))?;
        verify_image(&versions, &version)
            .await
            .map_err(|e| internal_error("Invalid image", e))?;

        write_version(&root, TARGET_VERSION_FILE, &version)
            .await
            .map_err(|e| internal_error("Failed to write target version", e))?;
        volume
            .flush()
            .await
            .map_err(|e| internal_error("Failed to flush the SD card", e))?;
        ota_data::select_factory_partition(&mut *self.flash.borrow_mut(), self.ota_data_offset)
            .map_err(|e| internal_error("Failed to erase OTA data partition", e))?;

        info!("activated {}", version);
        self.request_restart();
        Ok(NO_CONTENT)
    }
}

struct ImageUpload<'a, D: BlockDevice<BLOCK_LEN>, TP: TimeProvider, F: NorFlash> {
    api: &'a Api<D, TP, F>,
}

impl<D: BlockDevice<BLOCK_LEN>, TP: TimeProvider, F: NorFlash> RequestHandlerService<(), (String,)>
    for ImageUpload<'_, D, TP, F>
{
    async fn call_request_handler_service<R: Read, W: ResponseWriter<Error = R::Error>>(
        &self,
        (): &(),
        (version,): (String,),
        mut request: Request<'_, R>,
        response_writer: W,
    ) -> Result<ResponseSent, W::Error> {
        let response = self
            .api
            .store_image(&version, request.body_connection.body())
            .await;
        response
            .write_to(request.body_connection.finalize().await?, response_writer)
            .await
    }
}

async fn write_image<R, IO, TP, OCC>(
    versions: &Dir<'_, IO, TP, OCC>,
    version: &Version,
    body: RequestBody<'_, R>,
) -> Result<(), ErrorResponse>
where
    R: Read,
    IO: ReadWriteSeek,
    TP: TimeProvider,
    OCC: OemCpConverter,
{
    let mut file = versions
        .create_file(version)
        .await
        .map_err(|e| internal_error("Failed to open file", e))?;
    file.truncate()
        .await
        .map_err(|e| internal_error("Failed to truncate file", e))?;
    let copied = copy_body(body, &mut file).await;
    file.flush()
        .await
        .map_err(|e| internal_error("Failed to flush file", e))?;
    copied
}

async fn copy_body<R, IO, TP, OCC>(
    body: RequestBody<'_, R>,
    file: &mut File<'_, IO, TP, OCC>,
) -> Result<(), ErrorResponse>
where
    R: Read,
    IO: ReadWriteSeek,
    TP: TimeProvider,
    OCC: OemCpConverter,
{
    let content_length = body.content_length();
    let mut reader = body.reader().with_different_timeout(UPLOAD_TIMEOUT);
    let mut chunk = Aligned::<A4, _>([0; CHUNK_LEN]);
    let mut written = 0;
    while written < content_length {
        let chunk_len = CHUNK_LEN.min(content_length - written);
        with_timeout(
            UPLOAD_IDLE_TIMEOUT,
            reader.read_exact(&mut chunk[..chunk_len]),
        )
        .await
        .map_err(|e| incomplete_upload(written, content_length, e))?
        .map_err(|e| incomplete_upload(written, content_length, e))?;
        file.write_all(&chunk[..chunk_len])
            .await
            .map_err(|e| internal_error("Failed to write", e))?;
        written += chunk_len;
    }
    Ok(())
}

fn parse_version(version: &str) -> Result<Version, ErrorResponse> {
    let is_file_name = !version.contains(['/', '\\']) && !matches!(version, "" | "." | "..");
    // The loader trims the content of the version files
    let is_trimmed = version.trim() == version;
    Version::try_from(version)
        .ok()
        .filter(|_| is_file_name && is_trimmed)
        .ok_or_else(|| {
            (
                StatusCode::BAD_REQUEST,
                format!(
                    "Invalid version, use a file name with up to {} characters",
                    MAX_VERSION_LEN
                ),
            )
        })
}

fn incomplete_upload(written: usize, expected: usize, error: impl Debug) -> ErrorResponse {
    warn!(
        "upload stopped after {} of {} bytes: {:?}",
        written, expected, error
    );
    (
        StatusCode::BAD_REQUEST,
        format!("Received only {} of {} bytes", written, expected),
    )
}

fn internal_error(message: &str, error: impl Debug) -> ErrorResponse {
    warn!("{}: {:?}", message, error);
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        format!("{}: {:?}", message, error),
    )
}
