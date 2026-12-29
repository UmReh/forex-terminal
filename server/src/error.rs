use axum::Json;
use axum::extract::FromRequest;
use axum::extract::rejection::JsonRejection;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use utoipa::ToSchema;
use uuid::Uuid;

#[derive(Debug)]
pub enum AppError {
    InvalidRequest(String),
    InvalidCredentials,
    Unauthorized,
    NotFound,
    MethodNotAllowed,
    Internal(String),
}

#[derive(Serialize, ToSchema)]
#[schema(as = Error)]
pub struct ErrorBody {
    error: ErrorDetail,
}

#[derive(Serialize, ToSchema)]
struct ErrorDetail {
    code: &'static str,
    message: String,
    request_id: String,
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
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
        let error = ErrorDetail {
            code,
            message,
            request_id,
        };
        (status, Json(ErrorBody { error })).into_response()
    }
}

impl From<sqlx::Error> for AppError {
    fn from(error: sqlx::Error) -> Self {
        Self::Internal(error.to_string())
    }
}

// Json, but a bad body is reported in our error format
#[derive(FromRequest)]
#[from_request(via(Json), rejection(AppError))]
pub struct ApiJson<T>(pub T);

impl From<JsonRejection> for AppError {
    fn from(rejection: JsonRejection) -> Self {
        Self::InvalidRequest(rejection.body_text())
    }
}
