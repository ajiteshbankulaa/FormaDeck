use axum::{routing::get, Json, Router};
use serde_json::{json, Value};

/// Minimal local health router stub to be expanded by Agent E (`wave1/agent-e-control`).
pub fn build_router() -> Router {
    Router::new().route("/health", get(health_handler))
}

async fn health_handler() -> Json<Value> {
    Json(json!({
        "service": "formadeck-control",
        "status": "ok",
        "schema_version": uiflow_core::SCHEMA_VERSION_V1
    }))
}
