pub mod auth;
mod candles;
#[cfg(test)]
mod contract_test;
mod health;
mod instruments;
#[cfg(test)]
mod order_tests;
mod orders;
#[cfg(test)]
mod tests;
mod ws;
#[cfg(test)]
mod ws_tests;

use std::sync::Arc;
use std::sync::atomic::AtomicU64;

use axum::Router;
use axum::http::header::{AUTHORIZATION, CONTENT_TYPE, HeaderName};
use axum::http::{HeaderValue, Method};
use axum::routing::{get, post};
use sqlx::PgPool;
use tower_http::cors::CorsLayer;

use self::auth::JwtKeys;
use crate::error::AppError;
use crate::prices::Prices;
use crate::trading::Trading;

// The terminal in a browser, then the desktop app on Windows and on macOS/Linux
const ALLOWED_ORIGINS: [HeaderValue; 3] = [
    HeaderValue::from_static("http://localhost:1420"),
    HeaderValue::from_static("http://tauri.localhost"),
    HeaderValue::from_static("tauri://localhost"),
];

#[derive(Clone)]
pub struct AppState {
    pub db: PgPool,
    pub jwt: JwtKeys,
    pub prices: Arc<Prices>,
    pub trading: Arc<Trading>,
    // Number of the last WebSocket message
    pub last_seq: Arc<AtomicU64>,
}

pub fn router(state: AppState) -> Router {
    let v1 = Router::new()
        .route("/account", get(orders::get_account))
        .route("/auth/login", post(auth::login))
        .route("/auth/refresh", post(auth::refresh))
        .route("/auth/logout", post(auth::logout))
        .route("/candles", get(candles::list_candles))
        .route("/health", get(health::get_health))
        .route("/instruments", get(instruments::list_instruments))
        .route(
            "/orders",
            get(orders::list_orders).post(orders::place_order),
        )
        .route("/orders/{order_id}", get(orders::get_order))
        .route("/positions", get(orders::list_positions))
        .route(
            "/positions/{position_id}/close",
            post(orders::close_position),
        )
        .route("/ws", get(ws::connect));

    Router::new()
        .nest("/api/v1", v1)
        .fallback(async || AppError::NotFound)
        .method_not_allowed_fallback(async || AppError::MethodNotAllowed)
        .layer(cors())
        .with_state(state)
}

fn cors() -> CorsLayer {
    CorsLayer::new()
        .allow_origin(ALLOWED_ORIGINS)
        .allow_methods([Method::GET, Method::POST])
        .allow_headers([
            AUTHORIZATION,
            CONTENT_TYPE,
            HeaderName::from_static("idempotency-key"),
        ])
}
