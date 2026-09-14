/// Embedded webhook receiver mock.
///
/// Replaces the inline Python heredoc webhook receiver used by `webhook/demo.sh`.
///
/// Accepts POST requests, parses JSON, and records the received payloads.
/// The `/_htest/received` endpoint returns all recorded payloads for test assertions.
use std::net::SocketAddr;
use std::sync::Arc;
use axum::{
    Router,
    extract::State,
    http::StatusCode,
    response::IntoResponse,
    routing::{get, post},
    Json,
};
use serde_json::Value;
use tokio::sync::RwLock;

use super::MockServer;

#[derive(Default)]
struct ReceivedHooks {
    payloads: Vec<Value>,
}

type SharedHooks = Arc<RwLock<ReceivedHooks>>;

pub async fn start(port: u16) -> anyhow::Result<MockServer> {
    let hooks: SharedHooks = Arc::new(RwLock::new(ReceivedHooks::default()));
    let addr = SocketAddr::from(([127, 0, 0, 1], port));

    let app = Router::new()
        // Accept webhooks on any path via POST
        .route("/*path", post(receive_hook))
        // Test verification endpoint
        .route("/_htest/received", get(get_received))
        .with_state(hooks);

    let listener = tokio::net::TcpListener::bind(addr).await
        .map_err(|e| anyhow::anyhow!("Webhook mock failed to bind port {}: {}", port, e))?;

    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    Ok(MockServer::new("webhook", port, handle))
}

async fn receive_hook(
    State(hooks): State<SharedHooks>,
    body: axum::body::Bytes,
) -> impl IntoResponse {
    let payload: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    hooks.write().await.payloads.push(payload);
    StatusCode::OK
}

async fn get_received(State(hooks): State<SharedHooks>) -> impl IntoResponse {
    let payloads = hooks.read().await.payloads.clone();
    Json(payloads)
}
