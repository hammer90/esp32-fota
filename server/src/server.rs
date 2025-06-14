use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Duration,
};

use anyhow::Result;
use embeddable_rest_server::{
    HandlerResult, HttpError, Request, RequestHandler, Response, RestServer, SpawnedRestServer,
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

    SpawnedRestServer::spawn(server, 8192)
}
