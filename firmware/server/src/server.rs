#![allow(
    clippy::redundant_allocation,
    reason = "embeddable_rest_server hands out the context as Arc<T>"
)]

use std::{
    collections::HashMap,
    fs::{read_dir, File, OpenOptions},
    io::Write,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Duration,
};

use anyhow::Result;
use embeddable_rest_server::{
    discard_body, handle_result, CancelHandler, HandlerResult, HttpError, Request, RequestHandler,
    Response, RestServer, SpawnedRestServer,
};
use esp_idf_sys::{
    esp, esp_partition_erase_range, esp_partition_find_first,
    esp_partition_subtype_t_ESP_PARTITION_SUBTYPE_DATA_OTA,
    esp_partition_type_t_ESP_PARTITION_TYPE_DATA,
};
use fota_utils::{fota_filename, fota_versions_dir, set_target_version, verify_image};
use log::{info, warn};
use serde::Serialize;

fn headers(max_age_minutes: u32, content_type: &str) -> Option<HashMap<String, String>> {
    Some(HashMap::from([
        (
            "Cache-Control".to_string(),
            format!("max-age={}", max_age_minutes * 60),
        ),
        (
            "Content-Type".to_string(),
            format!("{};charset=UTF-8", content_type),
        ),
    ]))
}

#[derive(Debug, Serialize)]
struct Info {
    git_sha: &'static str,
    rustc_semver: &'static str,
    package: &'static str,
}

fn build_info(_: Request, _: Arc<&AtomicBool>) -> Result<Response, Response> {
    let info = Info {
        git_sha: env!("VERGEN_GIT_SHA"),
        rustc_semver: env!("VERGEN_RUSTC_SEMVER"),
        package: env!("CARGO_PKG_NAME"),
    };
    let body = serde_json::to_string_pretty(&info)
        .map_err(|e| Response::fixed_string(500, None, &format!("Failed to serialize: {}", e)))?;
    Ok(Response::fixed_string(
        200,
        headers(60, "application/json"),
        &body,
    ))
}

fn handle_restart(_: Request, context: Arc<&AtomicBool>) -> Response {
    context.store(true, Ordering::Relaxed);
    Response::fixed_string(204, None, "")
}

fn build_firmware_list(_: Request, _: Arc<&AtomicBool>) -> Result<Response, Response> {
    let entries = read_dir(fota_versions_dir())
        .map_err(|e| Response::fixed_string(500, None, &format!("Failed to read dir: {}", e)))?;

    let mut files = vec![];
    for entry in entries {
        let entry = entry.map_err(|e| {
            Response::fixed_string(500, None, &format!("Failed to access entry: {}", e))
        })?;
        let meta = entry.metadata().map_err(|e| {
            Response::fixed_string(
                500,
                None,
                &format!(
                    "Failed to read metadata for {}: {}",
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
    let body = serde_json::to_string_pretty(&files)
        .map_err(|e| Response::fixed_string(500, None, &format!("Failed to serialize: {}", e)))?;
    Ok(Response::fixed_string(
        200,
        headers(60, "application/json"),
        &body,
    ))
}

struct FileWriter {
    file: File,
    version: String,
}

impl FileWriter {
    fn open(version: Option<String>) -> Box<dyn RequestHandler> {
        if version.is_none() {
            return CancelHandler::new(400, None, "No version in path");
        }
        let version = version.unwrap();
        let file = OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .open(fota_filename(&version));
        match file {
            Ok(file) => Box::new(Self { file, version }),
            Err(e) => CancelHandler::new(500, None, &format!("Failed to open file: {}", e)),
        }
    }
}

impl RequestHandler for FileWriter {
    fn chunk(&mut self, chunk: Vec<u8>) -> HandlerResult {
        let write = self.file.write_all(chunk.as_slice());
        if let Err(e) = write {
            return HandlerResult::Abort(Response::fixed_string(
                500,
                None,
                &format!("Failed to write: {}", e),
            ));
        }
        let flush = self.file.flush();
        if let Err(e) = flush {
            return HandlerResult::Abort(Response::fixed_string(
                500,
                None,
                &format!("Failed to flush: {}", e),
            ));
        }
        HandlerResult::Continue
    }

    fn end(&mut self, _: Option<HashMap<String, String>>) -> Response {
        let close = self.file.sync_all();
        if let Err(e) = close {
            return Response::fixed_string(500, None, &format!("Failed to sync: {}", e));
        }
        if let Err(e) = verify_image(&self.version) {
            return Response::fixed_string(
                400,
                None,
                &format!("Invalid image {}: {}", self.version, e),
            );
        }
        Response::fixed_string(204, None, "")
    }
}

fn handle_activate(req: Request, context: Arc<&AtomicBool>) -> Response {
    let version = req.params.get("version");
    if version.is_none() {
        return Response::fixed_string(400, None, "No version in path");
    }
    let version = version.unwrap();
    if let Err(e) = verify_image(version) {
        return Response::fixed_string(500, None, &format!("Invalid image {}: {}", version, e));
    }
    if let Err(e) = set_target_version(version) {
        return Response::fixed_string(
            500,
            None,
            &format!("Failed to write target version {}: {}", version, e),
        );
    }
    unsafe {
        let ota_data_partition = esp_partition_find_first(
            esp_partition_type_t_ESP_PARTITION_TYPE_DATA,
            esp_partition_subtype_t_ESP_PARTITION_SUBTYPE_DATA_OTA,
            std::ptr::null(),
        );
        if ota_data_partition.is_null() {
            return Response::fixed_string(500, None, "Failed to find OTA data partition");
        }
        if let Err(e) = esp!(esp_partition_erase_range(
            ota_data_partition,
            0,
            (*ota_data_partition).size as usize
        )) {
            return Response::fixed_string(
                500,
                None,
                &format!("Failed to erase OTA data partition: {}", e),
            );
        }
    }
    context.store(true, Ordering::Relaxed);
    Response::fixed_string(204, None, "")
}

pub fn server(stop: &'static AtomicBool) -> Result<SpawnedRestServer, HttpError> {
    let server = RestServer::new(
        "0.0.0.0".to_string(),
        80,
        1024,
        stop,
        Some(Duration::from_secs(1)),
    )?;
    let server = server.get("info", handle_result!(build_info))?;
    let server = server.post("restart", discard_body!(handle_restart))?;
    let server = server.get("firmware", handle_result!(build_firmware_list))?;
    let server = server.post("firmware/:version", |req, _| {
        FileWriter::open(req.params.get("version").cloned())
    })?;
    let server = server.post("firmware/:version/activate", discard_body!(handle_activate))?;

    SpawnedRestServer::spawn(server, 16384)
}
