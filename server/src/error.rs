use axum::Json;
use axum::extract::rejection::{JsonRejection, QueryRejection};
use axum::extract::{FromRequest, FromRequestParts, Query};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::domain::money::UnsupportedPair;

#[derive(Debug)]
pub enum AppError {
    InvalidRequest(String),
    InvalidCredentials,
    Unauthorized,
    NotFound,
    MethodNotAllowed,
    KeyReused,
    PositionClosed,
    InsufficientMargin,
    PriceUnavailable,
    Internal(String),
}

#[derive(Serialize, ToSchema)]
#[schema(as = Error)]
pub struct ErrorBody {
    error: ErrorDetail,
}

#[derive(Serialize, ToSchema)]
pub struct ErrorDetail {
    code: &'static str,
    message: String,
    request_id: String,
}

impl AppError {
    pub fn unknown_symbol(symbol: &str) -> Self {
        Self::InvalidRequest(format!("Unknown symbol {symbol}"))
    }

    pub fn into_detail(self) -> (StatusCode, ErrorDetail) {
        let request_id = format!("req_{}", Uuid::new_v4().simple());
        let (status, code, message) = match self {
            Self::InvalidRequest(problem) => (StatusCode::BAD_REQUEST, "INVALID_REQUEST", problem),
            Self::InvalidCredentials => (
                StatusCode::UNAUTHORIZED,
                "INVALID_CREDENTIALS",
                "Wrong email or password".into(),
            ),
            Self::Unauthorized => (
                StatusCode::UNAUTHORIZED,
                "UNAUTHORIZED",
                "Your session is missing or has ended. Log in again.".into(),
            ),
            Self::NotFound => (StatusCode::NOT_FOUND, "NOT_FOUND", "Not found".into()),
            Self::MethodNotAllowed => (
                StatusCode::METHOD_NOT_ALLOWED,
                "METHOD_NOT_ALLOWED",
                "This path does not support that method".into(),
            ),
            Self::KeyReused => (
                StatusCode::CONFLICT,
                "IDEMPOTENCY_KEY_REUSED",
                "Idempotency-Key was used for a different request".into(),
            ),
            Self::PositionClosed => (
                StatusCode::CONFLICT,
                "POSITION_CLOSED",
                "Position is already closed".into(),
            ),
            Self::InsufficientMargin => (
                StatusCode::UNPROCESSABLE_ENTITY,
                "INSUFFICIENT_MARGIN",
                "Not enough free margin".into(),
            ),
            Self::PriceUnavailable => (
                StatusCode::UNPROCESSABLE_ENTITY,
                "PRICE_UNAVAILABLE",
                "There is no current price for this symbol. Try again shortly.".into(),
            ),
            Self::Internal(cause) => {
                // The cause may name tables or hosts, so it goes to the log and not to the client
                tracing::error!(request_id, cause);
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "INTERNAL_ERROR",
                    "Something went wrong".into(),
                )
            }
        };
        let detail = ErrorDetail {
            code,
            message,
            request_id,
        };
        (status, detail)
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let (status, error) = self.into_detail();
        (status, Json(ErrorBody { error })).into_response()
    }
}

impl From<sqlx::Error> for AppError {
    fn from(error: sqlx::Error) -> Self {
        Self::Internal(error.to_string())
    }
}

impl From<UnsupportedPair> for AppError {
    fn from(_: UnsupportedPair) -> Self {
        Self::Internal("only pairs with USD are supported".into())
    }
}

// Json and Query, but a bad request is reported in our error format
#[derive(FromRequest)]
#[from_request(via(Json), rejection(AppError))]
pub struct ApiJson<T>(pub T);

#[derive(FromRequestParts)]
#[from_request(via(Query), rejection(AppError))]
pub struct ApiQuery<T>(pub T);

impl From<JsonRejection> for AppError {
    fn from(rejection: JsonRejection) -> Self {
        Self::InvalidRequest(rejection.body_text())
    }
}

impl From<QueryRejection> for AppError {
    fn from(rejection: QueryRejection) -> Self {
        Self::InvalidRequest(rejection.body_text())
    }
}
