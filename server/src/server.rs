use std::{collections::HashMap, sync::Arc, time::Duration};

use anyhow::Result;
use embeddable_rest_server::{HttpError, Request, Response, RestServer, SpawnedRestServer};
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

fn handle_info(_: Request, _: Arc<i32>) -> Response {
    match build_info() {
        Ok(resp) => resp,
        Err(resp) => resp,
    }
}

pub fn server() -> Result<SpawnedRestServer, HttpError> {
    let server = RestServer::new(
        "0.0.0.0".to_string(),
        80,
        1024,
        0,
        Some(Duration::from_secs(1)),
    )?;
    let server = server.get("info", handle_info)?;

    SpawnedRestServer::spawn(server, 8192)
}
