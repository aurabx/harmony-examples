/// Embedded DICOMweb mock server.
///
/// Replaces `dicomweb_server.py` used by dicom_to_dicomweb.
///
/// Supported endpoints:
///   GET  /dicom-web/studies                   → QIDO-RS (returns empty JSON array)
///   GET  /dicom-web/studies/{uid}/series      → QIDO-RS
///   POST /dicom-web/studies                   → STOW-RS (accepts multipart, returns 200)
///
/// Logs each request type so the DICOM-to-DICOMweb bridge test can verify bridging happened.
use std::net::SocketAddr;
use std::sync::Arc;
use axum::{
    Router,
    extract::{Path, State},
    http::StatusCode,
    response::IntoResponse,
    routing::get,
    body::Bytes,
};
use tokio::sync::RwLock;

use super::MockServer;

#[derive(Default)]
struct Log {
    entries: Vec<String>,
}

type SharedLog = Arc<RwLock<Log>>;

pub async fn start(port: u16) -> anyhow::Result<MockServer> {
    let log: SharedLog = Arc::new(RwLock::new(Log::default()));
    let addr = SocketAddr::from(([127, 0, 0, 1], port));

    let app = Router::new()
        .route("/dicom-web/studies", get(qido_studies).post(stow_studies))
        .route("/dicom-web/studies/:uid/series", get(qido_series))
        .route("/dicom-web/studies/:uid/series/:series/instances", get(qido_instances))
        // Stats endpoint for test verification
        .route("/_htest/log", get(get_log))
        .with_state(log);

    let listener = tokio::net::TcpListener::bind(addr).await
        .map_err(|e| anyhow::anyhow!("DICOMweb mock failed to bind port {}: {}", port, e))?;

    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    Ok(MockServer::new("dicomweb", port, handle))
}

async fn qido_studies(State(log): State<SharedLog>) -> impl IntoResponse {
    log.write().await.entries.push("DICOMweb GET /studies".to_string());
    (
        StatusCode::OK,
        [("Content-Type", "application/json")],
        "[]",
    )
}

async fn qido_series(
    State(log): State<SharedLog>,
    Path(uid): Path<String>,
) -> impl IntoResponse {
    log.write().await.entries.push(format!("DICOMweb GET /studies/{}/series", uid));
    (
        StatusCode::OK,
        [("Content-Type", "application/json")],
        "[]",
    )
}

async fn qido_instances(
    State(log): State<SharedLog>,
    Path((uid, series)): Path<(String, String)>,
) -> impl IntoResponse {
    log.write().await.entries.push(format!("DICOMweb GET /studies/{}/series/{}/instances", uid, series));
    (
        StatusCode::OK,
        [("Content-Type", "application/json")],
        "[]",
    )
}

async fn stow_studies(
    State(log): State<SharedLog>,
    body: Bytes,
) -> impl IntoResponse {
    log.write().await.entries.push(format!("DICOMweb POST /studies ({} bytes)", body.len()));
    StatusCode::OK
}

async fn get_log(State(log): State<SharedLog>) -> impl IntoResponse {
    let entries = log.read().await.entries.clone();
    (
        StatusCode::OK,
        [("Content-Type", "application/json")],
        serde_json::to_string(&entries).unwrap(),
    )
}
