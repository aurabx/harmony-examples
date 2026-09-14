/// Embedded static file server mock.
///
/// Replaces `python3 -m http.server` used by http-http, http-with-middleware,
/// http3-listener, and http-file-upload (for the upload target).
///
/// Serves files from a directory and also handles multipart file upload (POST).
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use axum::{
    Router,
    extract::{Path, State},
    http::StatusCode,
    response::IntoResponse,
    routing::get,
    body::Bytes,
};
use serde_json::json;
use tokio::sync::RwLock;

use super::MockServer;

struct ServerState {
    root: PathBuf,
    uploads: Vec<(String, Vec<u8>)>,
}

type SharedState = Arc<RwLock<ServerState>>;

pub async fn start(port: u16, root: PathBuf) -> anyhow::Result<MockServer> {
    tokio::fs::create_dir_all(&root).await?;

    let state: SharedState = Arc::new(RwLock::new(ServerState {
        root: root.clone(),
        uploads: Vec::new(),
    }));

    let addr = SocketAddr::from(([127, 0, 0, 1], port));

    let app = Router::new()
        .route("/", get(serve_index))
        .route("/*path", get(serve_file).post(handle_upload))
        // Upload result query endpoint
        .route("/_htest/uploads", get(list_uploads))
        .with_state(state);

    let listener = tokio::net::TcpListener::bind(addr).await
        .map_err(|e| anyhow::anyhow!("File server mock failed to bind port {}: {}", port, e))?;

    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    Ok(MockServer::new("file-server", port, handle))
}

async fn serve_index() -> impl IntoResponse {
    (StatusCode::OK, [("Content-Type", "application/json")], "{\"status\":\"running\"}")
}

async fn serve_file(
    State(state): State<SharedState>,
    Path(path): Path<String>,
) -> impl IntoResponse {
    let root = state.read().await.root.clone();
    let file_path = root.join(path.trim_start_matches('/'));

    match tokio::fs::read(&file_path).await {
        Ok(contents) => {
            let mime = mime_guess(&file_path);
            (
                StatusCode::OK,
                [(axum::http::header::CONTENT_TYPE, mime)],
                contents,
            ).into_response()
        }
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn handle_upload(
    State(state): State<SharedState>,
    Path(path): Path<String>,
    body: Bytes,
) -> impl IntoResponse {
    let filename = std::path::Path::new(&path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("upload")
        .to_string();

    let mut s = state.write().await;

    // Save to disk under root/files/
    let upload_dir = s.root.join("files");
    let _ = std::fs::create_dir_all(&upload_dir);
    let dest = upload_dir.join(&filename);
    let _ = std::fs::write(&dest, &body);

    s.uploads.push((filename.clone(), body.to_vec()));

    let location = format!("/files/{}", filename);
    (
        StatusCode::OK,
        [(axum::http::header::CONTENT_TYPE, "application/json")],
        serde_json::to_string(&json!({
            "status": "uploaded",
            "location": location,
            "size": body.len(),
        })).unwrap(),
    )
}

async fn list_uploads(State(state): State<SharedState>) -> impl IntoResponse {
    let s = state.read().await;
    let names: Vec<&str> = s.uploads.iter().map(|(n, _)| n.as_str()).collect();
    (
        StatusCode::OK,
        [("Content-Type", "application/json")],
        serde_json::to_string(&names).unwrap(),
    )
}

fn mime_guess(path: &std::path::Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()) {
        Some("json") => "application/json",
        Some("html") | Some("htm") => "text/html",
        Some("txt") => "text/plain",
        Some("zip") => "application/zip",
        _ => "application/octet-stream",
    }
}
