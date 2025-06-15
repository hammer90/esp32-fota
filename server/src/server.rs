use std::{
    collections::HashMap,
    fs::{File, OpenOptions},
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
    fn open(version: Option<String>) -> Box<dyn RequestHandler> {
        if version.is_none() {
            return CancelHandler::new(400, None, "No version in path");
        }
        let file = OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .open(format!("/sd/firmware/versions/{}", version.unwrap()));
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
    let server = server.post("firmware/:version", |req, _| {
        FileWriter::open(req.params.get("version").cloned())
    })?;

    SpawnedRestServer::spawn(server, 8192)
}
