use axum::{Json, Router, routing::get};
use serde_json::{Value, json};

pub fn router() -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/status", get(status))
}

async fn health() -> &'static str {
    "ok"
}

// `Json` positionne `Content-Type: application/json` (un `&str` serait servi en text/plain).
async fn status() -> Json<Value> {
    Json(json!({ "stage": "idle" }))
}
