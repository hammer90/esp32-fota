use anyhow::Result;
use axum::{routing::get, Json, Router};
use log::{error, info};
use serde::Serialize;
use tokio::runtime::Builder;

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

async fn inner_server() -> Result<()> {
    let app = Router::new().route("/info", get(info));

    let listener = tokio::net::TcpListener::bind("0.0.0.0:80").await?;
    axum::serve(listener, app).await?;
    Ok(())
}

fn start_in_runtime() -> Result<()> {
    let rt = Builder::new_current_thread().enable_io().build()?;
    rt.block_on(inner_server())
}

pub fn server() -> Result<()> {
    let handle =
        std::thread::Builder::new()
            .stack_size(65536)
            .spawn(move || match start_in_runtime() {
                Ok(_) => info!("server exited"),
                Err(e) => error!("server failed {}", e),
            })?;
    handle
        .join()
        .map_err(|e| {
            error!("failed to join the thread {:?}", e);
        })
        .unwrap();
    Ok(())
}
