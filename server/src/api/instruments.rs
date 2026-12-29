use axum::Json;
use axum::extract::State;
use serde::Serialize;
use utoipa::ToSchema;

use super::AppState;
use super::auth::AuthUser;
use crate::domain::types::Instrument;
use crate::error::{AppError, ErrorBody};

#[derive(Serialize, ToSchema)]
pub struct InstrumentList {
    instruments: Vec<Instrument>,
}

#[utoipa::path(get, path = "/instruments", responses(
    (status = 200, body = InstrumentList),
    (status = 401, body = ErrorBody),
    (status = 500, body = ErrorBody),
))]
pub async fn list_instruments(
    _user: AuthUser,
    State(state): State<AppState>,
) -> Result<Json<InstrumentList>, AppError> {
    let instruments = sqlx::query_as("SELECT * FROM instruments ORDER BY symbol")
        .fetch_all(&state.db)
        .await?;
    Ok(Json(InstrumentList { instruments }))
}
