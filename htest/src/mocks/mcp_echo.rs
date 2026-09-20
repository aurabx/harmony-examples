/// Embedded MCP echo backend mock.
///
/// Replaces `mock_backend.py` used by `mcp-to-http/demo.sh`.
///
/// Accepts POST requests and echoes the received JSON body back with metadata.
use std::net::SocketAddr;
use axum::{
    Router,
    extract::Request,
    http::StatusCode,
    response::IntoResponse,
    routing::post,
};
use serde_json::json;

use super::MockServer;

pub async fn start(port: u16) -> anyhow::Result<MockServer> {
    let addr = SocketAddr::from(([127, 0, 0, 1], port));

    // Route both "/" and "/*path": axum's `/*path` requires at least one
    // path segment, so a bare `POST /` (produced when Harmony's endpoint
    // strips its path prefix and no target path is configured) would 404
    // without the root route. Same pattern as file_server.rs.
    let app = Router::new()
        .route("/", post(echo_handler))
        .route("/*path", post(echo_handler));

    let listener = tokio::net::TcpListener::bind(addr).await
        .map_err(|e| anyhow::anyhow!("MCP echo mock failed to bind port {}: {}", port, e))?;

    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    Ok(MockServer::new("mcp-echo", port, handle))
}

async fn echo_handler(request: Request) -> impl IntoResponse {
    let path = request.uri().path().to_string();
    let body = axum::body::to_bytes(request.into_body(), usize::MAX)
        .await
        .unwrap_or_default();

    let received: serde_json::Value = serde_json::from_slice(&body)
        .unwrap_or(serde_json::Value::Null);

    let response = json!({
        "status": "success",
        "received": received,
        "endpoint": path,
        "message": "HTTP backend received the transformed MCP request",
    });

    (
        StatusCode::OK,
        [(axum::http::header::CONTENT_TYPE, "application/json")],
        serde_json::to_string(&response).unwrap(),
    )
}
