use anyhow::Result;
use axum::{
    body::Bytes,
    extract::{Path, Request},
    http::StatusCode,
    routing::{get, post},
    BoxError, Json, Router,
};
use esp_idf_sys::{
    esp, esp_ota_get_running_partition, esp_ota_get_state_partition,
    esp_ota_img_states_t_ESP_OTA_IMG_PENDING_VERIFY, esp_ota_mark_app_valid_cancel_rollback,
    esp_partition_erase_range, esp_partition_find_first,
    esp_partition_subtype_t_ESP_PARTITION_SUBTYPE_DATA_OTA,
    esp_partition_type_t_ESP_PARTITION_TYPE_DATA,
};
use fota_utils::{fota_filename, fota_versions_dir, set_target_version, verify_image_async};
use futures_util::{Stream, TryStreamExt};
use log::{error, info, warn};
use serde::{Deserialize, Serialize};
use std::{
    fs::read_to_string,
    io,
    pin::pin,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};
use tokio::runtime::Builder;
use tokio::{fs::File, time::sleep};
use tokio_util::io::StreamReader;

static STOP: AtomicBool = AtomicBool::new(false);

#[derive(Debug, Serialize)]
struct Info {
    git_sha: &'static str,
    rustc_semver: &'static str,
    package: &'static str,
}

async fn info() -> Json<Info> {
    let info = Info {
        git_sha: env!("VERGEN_GIT_SHA"),
        rustc_semver: env!("VERGEN_RUSTC_SEMVER"),
        package: env!("CARGO_PKG_NAME"),
    };
    Json(info)
}

async fn list() -> Result<Json<Vec<String>>, (StatusCode, String)> {
    let mut files = vec![];
    let mut entries = tokio::fs::read_dir(fota_versions_dir())
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Failed to read dir: {}", e),
            )
        })?;
    while let Some(entry) = entries.next_entry().await.map_err(|e| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Failed to access entry: {}", e),
        )
    })? {
        let meta = entry.metadata().await.map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!(
                    "Failed to read metadata for {}, {}",
                    entry.path().display(),
                    e
                ),
            )
        })?;

        if meta.is_file() {
            let file_name = entry.file_name();
            if let Some(file_name) = file_name.to_str() {
                files.push(file_name.to_owned());
            } else {
                warn!("Failed to convert {}", entry.path().display());
            }
        } else {
            info!("{} is not a file", entry.path().display());
        }
    }
    Ok(Json(files))
}

async fn write_image(
    Path(version): Path<String>,
    request: Request,
) -> Result<(), (StatusCode, String)> {
    stream_to_file(&version, request.into_body().into_data_stream()).await?;
    info!("new image written {}", version);
    verify_image_async(&version).await.map_err(|e| {
        (
            StatusCode::BAD_REQUEST,
            format!("Invalid image {}: {}", version, e),
        )
    })
}

async fn stream_to_file<S, E>(version: &str, stream: S) -> Result<(), (StatusCode, String)>
where
    S: Stream<Item = Result<Bytes, E>>,
    E: Into<BoxError>,
{
    if !path_is_valid(version) {
        return Err((StatusCode::BAD_REQUEST, "Invalid path".to_owned()));
    }

    async {
        // Convert the stream into an `AsyncRead`.
        let body_with_io_error = stream.map_err(io::Error::other);
        let mut body_reader = pin!(StreamReader::new(body_with_io_error));

        // Create the file. `File` implements `AsyncWrite`.
        let path = fota_filename(version);
        let mut file = File::create(path).await?;

        // Copy the body into the file.
        tokio::io::copy_buf(&mut body_reader, &mut file).await?;

        Ok::<_, io::Error>(())
    }
    .await
    .map_err(|err| (StatusCode::INTERNAL_SERVER_ERROR, err.to_string()))
}

fn path_is_valid(path: &str) -> bool {
    let path = std::path::Path::new(path);
    let mut components = path.components().peekable();

    if let Some(first) = components.peek() {
        if !matches!(first, std::path::Component::Normal(_)) {
            return false;
        }
    }

    components.count() == 1
}

async fn activate_image(Path(version): Path<String>) -> Result<(), (StatusCode, String)> {
    if let Err(e) = verify_image_async(&version).await {
        return Err((
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Invalid image {}: {}", version, e),
        ));
    }
    if let Err(e) = set_target_version(&version) {
        return Err((
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Failed to write target version {}: {}", version, e),
        ));
    }
    unsafe {
        let ota_data_partition = esp_partition_find_first(
            esp_partition_type_t_ESP_PARTITION_TYPE_DATA,
            esp_partition_subtype_t_ESP_PARTITION_SUBTYPE_DATA_OTA,
            std::ptr::null(),
        );
        if ota_data_partition.is_null() {
            return Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                "Failed to find OTA data partition".to_owned(),
            ));
        }
        if let Err(e) = esp!(esp_partition_erase_range(
            ota_data_partition,
            0,
            (*ota_data_partition).size as usize
        )) {
            return Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Failed to erase OTA data partition: {}", e),
            ));
        }
        STOP.store(true, Ordering::Relaxed);
        Ok(())
    }
}

async fn restart() {
    STOP.store(true, Ordering::Relaxed);
}

async fn wait_for_stop() {
    while !STOP.load(Ordering::Relaxed) {
        sleep(Duration::from_millis(100)).await;
    }
}

async fn inner_server() -> Result<()> {
    let app = Router::new()
        .route("/info", get(info))
        .route("/firmware", get(list))
        .route("/firmware/{version}", post(write_image))
        .route("/firmware/{version}/activate", post(activate_image))
        .route("/restart", post(restart));

    let listener = tokio::net::TcpListener::bind("0.0.0.0:80").await?;
    info!("starting server");
    axum::serve(listener, app)
        .with_graceful_shutdown(wait_for_stop())
        .await?;
    Ok(())
}

fn start_in_runtime(thread_stack_size: usize) -> Result<()> {
    let rt = Builder::new_current_thread()
        .enable_time()
        .enable_io()
        .thread_stack_size(thread_stack_size)
        .build()?;
    rt.block_on(inner_server())
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
struct TokioConfig {
    stack_size: usize,
    thread_stack_size: usize,
}

fn load_tokio_config() -> Result<TokioConfig> {
    let file = read_to_string("/sd/config/tokio.ron")?;
    Ok(ron::from_str(&file)?)
}

pub fn mark_ota_valid() {
    unsafe {
        let app_partition = esp_ota_get_running_partition();
        let mut ota_state = 0;
        let result = esp!(esp_ota_get_state_partition(app_partition, &mut ota_state));
        info!("get OTA state: {:?}", result);
        info!("OTA state for current partition: {}", ota_state);
        if result.is_err() || ota_state == esp_ota_img_states_t_ESP_OTA_IMG_PENDING_VERIFY {
            esp_ota_mark_app_valid_cancel_rollback();
            info!("Marked app as functional");
        } else {
            info!("Already marked as functional, skipping");
        }
    }
}

pub fn server() -> Result<()> {
    let config = load_tokio_config()?;
    info!("loaded config: {:?}", config);
    let handle = std::thread::Builder::new()
        .stack_size(config.stack_size)
        .spawn(move || match start_in_runtime(config.thread_stack_size) {
            Ok(_) => info!("server exited"),
            Err(e) => error!("server failed {}", e),
        })?;
    for _ in 0..100 {
        if handle.is_finished() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    if !handle.is_finished() {
        // is the server is stable for 10s, mark ota as valid
        mark_ota_valid();
    }
    handle
        .join()
        .map_err(|e| {
            error!("failed to join the thread {:?}", e);
        })
        .unwrap();
    Ok(())
}
