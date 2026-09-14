/// Embedded JMIX mock server.
///
/// Replaces the inline Python `mock_jmix_server.py` used by jmix-backend and dicom-to-jmix.
///
/// Supported endpoints:
///   POST /api/jmix                        → 201 {"id": "<uuid>", "status": "stored"}
///   GET  /api/jmix/<id>                   → 200 application/zip (the stored bytes)
///   GET  /api/jmix/<id>/manifest          → 200 {"id": ..., "type": "envelope", "version": 1}
///   GET  /api/jmix?studyInstanceUid=...   → 200 application/zip (last uploaded)
///   GET  /api/jmix/stats                  → 200 {"envelope_count": N, "envelope_ids": [...]}
use std::collections::HashMap;
use std::sync::Arc;
use std::net::SocketAddr;
use axum::{
    Router,
    extract::{Path, Query, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
    body::Bytes,
};
use serde_json::json;
use tokio::sync::RwLock;
use uuid::Uuid;

use super::MockServer;

#[derive(Default)]
struct Store {
    envelopes: HashMap<String, Vec<u8>>,
    last_id: Option<String>,
}

type SharedStore = Arc<RwLock<Store>>;

pub async fn start(port: u16) -> anyhow::Result<MockServer> {
    let store: SharedStore = Arc::new(RwLock::new(Store::default()));
    let addr = SocketAddr::from(([127, 0, 0, 1], port));

    let app = Router::new()
        .route("/api/jmix", post(post_envelope).get(get_by_study_uid))
        .route("/api/jmix/stats", get(get_stats))
        .route("/api/jmix/:id", get(get_envelope))
        .route("/api/jmix/:id/manifest", get(get_manifest))
        .with_state(store);

    let listener = tokio::net::TcpListener::bind(addr).await
        .map_err(|e| anyhow::anyhow!("JMIX mock failed to bind port {}: {}", port, e))?;

    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    Ok(MockServer::new("jmix", port, handle))
}

async fn post_envelope(
    State(store): State<SharedStore>,
    body: Bytes,
) -> impl IntoResponse {
    let id = Uuid::new_v4().to_string();
    let mut s = store.write().await;
    s.envelopes.insert(id.clone(), body.to_vec());
    s.last_id = Some(id.clone());
    (
        StatusCode::CREATED,
        [(header::CONTENT_TYPE, "application/json")],
        serde_json::to_string(&json!({"id": id, "status": "stored"})).unwrap(),
    )
}

async fn get_by_study_uid(
    State(store): State<SharedStore>,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let s = store.read().await;
    // Return the last uploaded envelope regardless of study UID (mirrors Python mock behaviour).
    if let Some(ref last_id) = s.last_id {
        if let Some(data) = s.envelopes.get(last_id) {
            return (
                StatusCode::OK,
                [(header::CONTENT_TYPE, "application/zip")],
                data.clone(),
            ).into_response();
        }
    }
    // No envelopes yet — return empty JSON list.
    let _ = params; // params consumed for study UID but we ignore value here
    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, "application/json")],
        serde_json::to_string(&json!({"envelopes": []})).unwrap().into_bytes(),
    ).into_response()
}

async fn get_stats(State(store): State<SharedStore>) -> impl IntoResponse {
    let s = store.read().await;
    let ids: Vec<&str> = s.envelopes.keys().map(|k| k.as_str()).collect();
    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, "application/json")],
        serde_json::to_string(&json!({
            "envelope_count": s.envelopes.len(),
            "envelope_ids": ids,
        })).unwrap(),
    )
}

async fn get_envelope(
    State(store): State<SharedStore>,
    Path(id): Path<String>,
) -> Response {
    let s = store.read().await;
    match s.envelopes.get(&id) {
        Some(data) => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "application/zip")],
            data.clone(),
        ).into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn get_manifest(
    State(store): State<SharedStore>,
    Path(id): Path<String>,
) -> Response {
    let s = store.read().await;
    if s.envelopes.contains_key(&id) {
        (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "application/json")],
            serde_json::to_string(&json!({
                "id": id,
                "type": "envelope",
                "version": 1,
            })).unwrap(),
        ).into_response()
    } else {
        StatusCode::NOT_FOUND.into_response()
    }
}
