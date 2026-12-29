// Runs requests through the real router. Needs the database from server/.env.

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{HeaderMap, Request, StatusCode};
use serde_json::{Value, json};
use tower::ServiceExt;

use super::{AppState, router};
use crate::db::test_database;

async fn app() -> Router {
    router(AppState {
        db: test_database().await,
    })
}

async fn send(app: &Router, request: Request<Body>) -> (StatusCode, HeaderMap, Value) {
    let response = app.clone().oneshot(request).await.unwrap();
    let (parts, body) = response.into_parts();
    let bytes = to_bytes(body, usize::MAX).await.unwrap();
    (
        parts.status,
        parts.headers,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

fn get(path: &str) -> Request<Body> {
    Request::get(path).body(Body::empty()).unwrap()
}

#[tokio::test]
async fn health_checks_the_database() {
    let database = test_database().await;
    let app = router(AppState {
        db: database.clone(),
    });
    let (status, _, body) = send(&app, get("/api/v1/health")).await;
    assert_eq!((status, body), (StatusCode::OK, json!({ "status": "ok" })));

    database.close().await;
    let (status, _, body) = send(&app, get("/api/v1/health")).await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(body["error"]["message"], "Something went wrong");
}

#[tokio::test]
async fn instruments_use_decimal_strings() {
    let (status, _, body) = send(&app().await, get("/api/v1/instruments")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["instruments"].as_array().unwrap().len(), 3);
    assert_eq!(
        body["instruments"][2],
        json!({
            "symbol": "USDJPY", "base_currency": "USD", "quote_currency": "JPY", "digits": 3,
            "contract_size": "100000", "min_volume": "0.01", "max_volume": "50.00", "volume_step": "0.01",
        })
    );
}

#[tokio::test]
async fn unknown_paths_and_methods_use_the_error_format() {
    let app = app().await;
    let (status, _, body) = send(&app, get("/api/v1/nope")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "NOT_FOUND");
    assert!(
        body["error"]["request_id"]
            .as_str()
            .unwrap()
            .starts_with("req_")
    );

    let request = Request::post("/api/v1/health").body(Body::empty()).unwrap();
    let (status, _, body) = send(&app, request).await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(body["error"]["code"], "METHOD_NOT_ALLOWED");
}

#[tokio::test]
async fn only_the_terminal_may_call_from_a_web_page() {
    let app = app().await;
    let origins = [
        ("http://localhost:1420", true),
        ("http://tauri.localhost", true),
        ("tauri://localhost", true),
        ("http://localhost:3000", false),
        ("https://evil.example", false),
    ];
    for (origin, allowed) in origins {
        let mut request = get("/api/v1/health");
        request
            .headers_mut()
            .insert("origin", origin.parse().unwrap());
        let (_, headers, _) = send(&app, request).await;
        let answer = headers.get("access-control-allow-origin");
        assert_eq!(
            answer.is_some_and(|value| value == origin),
            allowed,
            "{origin}"
        );
    }
}
