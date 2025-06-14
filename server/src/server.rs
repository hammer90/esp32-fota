use std::{
    collections::HashMap,
    fs::{create_dir_all, File, OpenOptions},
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

struct RestartHandler<'a> {
    stop: Arc<&'a AtomicBool>,
}

impl<'a> RequestHandler for RestartHandler<'a> {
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

impl FileWriter {
    fn open(version: &str, file_type: &str) -> Result<Box<Self>, String> {
        let folder = format!("/sd/firmware/versions/{}", version);
        create_dir_all(&folder).map_err(|e| format!("Failed to create dirs: {}", e))?;
        let file = OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .open(format!("{}/{}", folder, file_type))
            .map_err(|e| format!("Failed to open file: {}", e))?;

        Ok(Box::new(Self { file }))
    }

    fn new(version: Option<String>, file_type: &str) -> Box<dyn RequestHandler> {
        if let Some(version) = version {
            match Self::open(&version, file_type) {
                Ok(handler) => handler,
                Err(body) => CancelHandler::new(500, None, &body),
            }
        } else {
            CancelHandler::new(400, None, "No version in path")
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
        Box::new(RestartHandler {
            stop: context.clone(),
        })
    })?;
    let server = server.post("firmware/:version/hash", |req, _| {
        FileWriter::new(req.params.get("version").cloned(), "hash")
    })?;
    let server = server.post("firmware/:version/image", |req, _| {
        FileWriter::new(req.params.get("version").cloned(), "image")
    })?;

    SpawnedRestServer::spawn(server, 8192)
}
