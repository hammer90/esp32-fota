use std::{
    collections::HashMap,
    fs::{exists, write, File, OpenOptions},
    io::Write,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Duration,
};

use anyhow::Result;
use embeddable_rest_server::{
    CancelHandler, HandlerResult, HttpError, Request, RequestHandler, Response, RestServer,
    SpawnedRestServer,
};
use esp_idf_sys::{
    esp, esp_partition_erase_range, esp_partition_find_first,
    esp_partition_subtype_t_ESP_PARTITION_SUBTYPE_DATA_OTA,
    esp_partition_type_t_ESP_PARTITION_TYPE_DATA,
};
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
}

fn build_info() -> Result<Response, Response> {
    let info = Info {
        git_sha: env!("VERGEN_GIT_SHA"),
        rustc_semver: env!("VERGEN_RUSTC_SEMVER"),
    };
    let body = serde_json::to_string_pretty(&info)
        .map_err(|e| Response::fixed_string(500, None, &format!("Failed to serialize: {}", e)))?;
    Ok(Response::fixed_string(
        200,
        headers(60, "application/json"),
        &body,
    ))
}

fn handle_info(_: Request, _: Arc<&AtomicBool>) -> Response {
    match build_info() {
        Ok(resp) => resp,
        Err(resp) => resp,
    }
}

struct RestartHandler {
    stop: Arc<&'static AtomicBool>,
}

impl RestartHandler {
    fn new(stop: Arc<&'static AtomicBool>) -> Box<Self> {
        Box::new(Self { stop })
    }
}

impl RequestHandler for RestartHandler {
    fn chunk(&mut self, _: Vec<u8>) -> HandlerResult {
        HandlerResult::Continue
    }

    fn end(&mut self, _: Option<HashMap<String, String>>) -> Response {
        self.stop.store(true, Ordering::Relaxed);
        Response::fixed_string(204, None, "")
    }
}

struct FileWriter {
    file: File,
}

fn file_for_version(version: &str) -> String {
    format!("/sd/firmware/versions/{}", version)
}

impl FileWriter {
    fn open(version: Option<String>) -> Box<dyn RequestHandler> {
        if version.is_none() {
            return CancelHandler::new(400, None, "No version in path");
        }
        let file = OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .open(&file_for_version(&version.unwrap()));
        match file {
            Ok(file) => Box::new(Self { file }),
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
        Response::fixed_string(204, None, "")
    }
}

struct ActivateHandler {
    stop: Arc<&'static AtomicBool>,
    version: String,
}

impl ActivateHandler {
    fn new(version: Option<String>, stop: Arc<&'static AtomicBool>) -> Box<dyn RequestHandler> {
        if version.is_none() {
            return CancelHandler::new(400, None, "No version in path");
        }
        let version = version.unwrap();
        let file_name = file_for_version(&version);
        if !exists(file_name).unwrap_or_default() {
            return CancelHandler::new(404, None, &format!("Version {} does not exists", version));
        }
        Box::new(Self { stop, version })
    }
}

impl RequestHandler for ActivateHandler {
    fn chunk(&mut self, _: Vec<u8>) -> HandlerResult {
        HandlerResult::Continue
    }

    fn end(&mut self, _: Option<HashMap<String, String>>) -> Response {
        if let Err(e) = write("/sd/firmware/target", &self.version) {
            return Response::fixed_string(
                500,
                None,
                &format!("Failed to write target version {}: {}", self.version, e),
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
        self.stop.store(true, Ordering::Relaxed);
        Response::fixed_string(204, None, "")
    }
}

pub fn server(stop: &'static AtomicBool) -> Result<SpawnedRestServer, HttpError> {
    let server = RestServer::new(
        "0.0.0.0".to_string(),
        80,
        1024,
        stop,
        Some(Duration::from_secs(1)),
    )?;
    let server = server.get("info", handle_info)?;
    let server = server.post("restart", |_req, context| {
        RestartHandler::new(context.clone())
    })?;
    let server = server.post("firmware/:version", |req, _| {
        FileWriter::open(req.params.get("version").cloned())
    })?;
    let server = server.post("firmware/:version/activate", |req, context| {
        ActivateHandler::new(req.params.get("version").cloned(), context.clone())
    })?;

    SpawnedRestServer::spawn(server, 8192)
}
