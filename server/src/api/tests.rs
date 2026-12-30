// Runs requests through the real router. Needs the database from server/.env.

use std::sync::Arc;

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{HeaderMap, Request, StatusCode};
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;

use super::auth::JwtKeys;
use super::order_tests::FakeLp;
use super::{AppState, router};
use crate::db::test_database;
use crate::domain::types::{Instrument, now};
use crate::lp::sim;
use crate::prices::tests::test_prices;
use crate::trading::Trading;

async fn state_with(db: PgPool) -> (AppState, Arc<FakeLp>) {
    let instruments: Vec<Instrument> = sqlx::query_as("SELECT * FROM instruments")
        .fetch_all(&db)
        .await
        .unwrap();
    let (prices, lp) = (Arc::new(test_prices()), Arc::new(FakeLp::default()));
    let state = AppState {
        db: db.clone(),
        jwt: JwtKeys::new("a secret used only by these tests").unwrap(),
        prices: prices.clone(),
        trading: Arc::new(Trading::new(db, prices, lp.clone(), &instruments)),
        last_seq: Arc::default(),
    };
    (state, lp)
}

pub async fn test_state() -> (AppState, Arc<FakeLp>) {
    state_with(test_database().await).await
}

async fn app() -> Router {
    router(test_state().await.0)
}

pub async fn send(app: &Router, request: Request<Body>) -> (StatusCode, HeaderMap, Value) {
    let response = app.clone().oneshot(request).await.unwrap();
    let (parts, body) = response.into_parts();
    let bytes = to_bytes(body, usize::MAX).await.unwrap();
    (
        parts.status,
        parts.headers,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

pub fn get(path: &str) -> Request<Body> {
    Request::get(path).body(Body::empty()).unwrap()
}

pub fn post(path: &str, body: Value) -> Request<Body> {
    Request::post(path)
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap()
}

pub fn with_token(mut request: Request<Body>, token: &str) -> Request<Body> {
    let value = format!("Bearer {token}").parse().unwrap();
    request.headers_mut().insert("authorization", value);
    request
}

async fn instruments(app: &Router, token: &str) -> (StatusCode, Value) {
    let (status, _, body) = send(app, with_token(get("/api/v1/instruments"), token)).await;
    (status, body)
}

fn both_tokens(body: &Value) -> (String, String) {
    let text = |name: &str| body[name].as_str().unwrap().to_string();
    (text("access_token"), text("refresh_token"))
}

pub async fn login(app: &Router) -> (String, String) {
    login_as(app, "Demo@Example.com").await
}

pub async fn login_as(app: &Router, email: &str) -> (String, String) {
    let body = json!({ "email": email, "password": "demo-password" });
    let (status, _, body) = send(app, post("/api/v1/auth/login", body)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["expires_in"], 900);
    both_tokens(&body)
}

async fn refresh(app: &Router, token: &str) -> (StatusCode, Value) {
    let body = json!({ "refresh_token": token });
    let (status, _, body) = send(app, post("/api/v1/auth/refresh", body)).await;
    (status, body)
}

#[tokio::test]
async fn health_checks_the_database() {
    let database = test_database().await;
    let app = router(state_with(database.clone()).await.0);
    let (status, _, body) = send(&app, get("/api/v1/health")).await;
    assert_eq!((status, body), (StatusCode::OK, json!({ "status": "ok" })));

    database.close().await;
    let (status, _, body) = send(&app, get("/api/v1/health")).await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(body["error"]["message"], "Something went wrong");
}

#[tokio::test]
async fn instruments_use_decimal_strings() {
    let app = app().await;
    let (access_token, _) = login(&app).await;
    let (status, body) = instruments(&app, &access_token).await;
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

#[tokio::test]
async fn a_wrong_password_and_an_unknown_email_look_the_same() {
    let app = app().await;
    for (email, password) in [
        ("demo@example.com", "wrong"),
        ("nobody@example.com", "demo-password"),
    ] {
        let body = json!({ "email": email, "password": password });
        let (status, _, body) = send(&app, post("/api/v1/auth/login", body)).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(body["error"]["code"], "INVALID_CREDENTIALS");
        assert_eq!(body["error"]["message"], "Wrong email or password");
    }
}

#[tokio::test]
async fn a_bad_body_uses_the_error_format() {
    let request = post("/api/v1/auth/login", json!({ "email": "demo@example.com" }));
    let (status, _, body) = send(&app().await, request).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "INVALID_REQUEST");
}

#[tokio::test]
async fn protected_endpoints_need_a_valid_token() {
    let app = app().await;
    let (status, _, _) = send(&app, get("/api/v1/instruments")).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (_, refresh_token) = login(&app).await;
    for wrong in ["", "nonsense", &refresh_token] {
        let (status, body) = instruments(&app, wrong).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(body["error"]["code"], "UNAUTHORIZED");
    }
}

#[tokio::test]
async fn refresh_gives_new_tokens() {
    let app = app().await;
    let (_, first) = login(&app).await;
    let (status, body) = refresh(&app, &first).await;
    assert_eq!(status, StatusCode::OK);
    let (access_token, second) = both_tokens(&body);
    assert_ne!(second, first);
    assert_eq!(instruments(&app, &access_token).await.0, StatusCode::OK);
    assert_eq!(refresh(&app, &second).await.0, StatusCode::OK);
}

#[tokio::test]
async fn using_a_refresh_token_twice_ends_every_session() {
    let app = app().await;
    let (_, first) = login(&app).await;
    let (_, other_device) = login(&app).await;
    let (_, body) = refresh(&app, &first).await;
    let (_, second) = both_tokens(&body);

    assert_eq!(refresh(&app, &first).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(refresh(&app, &second).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(
        refresh(&app, &other_device).await.0,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn refresh_tokens_expire_and_are_stored_hashed() {
    let database = test_database().await;
    let app = router(state_with(database.clone()).await.0);
    let (_, token) = login(&app).await;

    let stored: Vec<u8> = sqlx::query_scalar("SELECT token_hash FROM refresh_tokens")
        .fetch_one(&database)
        .await
        .unwrap();
    assert_eq!(stored.len(), 32);
    assert_ne!(stored, token.as_bytes());

    sqlx::query("UPDATE refresh_tokens SET expires_at = now()")
        .execute(&database)
        .await
        .unwrap();
    assert_eq!(refresh(&app, &token).await.0, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn logout_ends_only_this_session() {
    let app = app().await;
    let (access_token, refresh_token) = login(&app).await;
    let (_, other_device) = login(&app).await;

    let request = post(
        "/api/v1/auth/logout",
        json!({ "refresh_token": refresh_token }),
    );
    let (status, _, _) = send(&app, with_token(request, &access_token)).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(
        refresh(&app, &refresh_token).await.0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(refresh(&app, &other_device).await.0, StatusCode::OK);
}

#[tokio::test]
async fn candles_are_limited_and_checked() {
    let (state, _) = test_state().await;
    state
        .prices
        .add_history("EURUSD", sim::history("EURUSD", 120))
        .await;
    let app = router(state);
    let (token, _) = login(&app).await;
    let candles = async |query: &str| {
        let request = get(&format!("/api/v1/candles?{query}"));
        send(&app, with_token(request, &token)).await
    };

    let (status, _, body) = candles("symbol=EURUSD&timeframe=M1&limit=2").await;
    assert_eq!(status, StatusCode::OK);
    let last = &body["candles"][1];
    assert_eq!(body["candles"].as_array().unwrap().len(), 2);
    assert_eq!(last["close"], "1.08440"); // The simulator's 1.08441 minus our markup
    assert!(last["time"].as_str().unwrap() <= now().to_rfc3339().as_str());

    let (_, _, body) = candles("symbol=EURUSD&timeframe=M1").await;
    assert_eq!(body["candles"].as_array().unwrap().len(), 120);

    for query in [
        "symbol=XAUUSD&timeframe=M1",
        "symbol=EURUSD&timeframe=M5",
        "symbol=EURUSD&timeframe=M1&limit=0",
        "symbol=EURUSD&timeframe=M1&limit=1001",
        "timeframe=M1",
    ] {
        let (status, _, body) = candles(query).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{query}");
        assert_eq!(body["error"]["code"], "INVALID_REQUEST");
    }
}
