use axum::Json;
use axum::extract::State;
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use super::AppState;
use super::auth::AuthUser;
use crate::domain::types::Candle;
use crate::error::{ApiQuery, AppError, ErrorBody};

#[derive(Deserialize, ToSchema)]
pub enum Timeframe {
    M1,
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct CandleQuery {
    symbol: String,
    // The only choice so far, but checked, so M5 is refused instead of silently returning M1
    #[serde(rename = "timeframe")]
    #[param(inline)]
    _timeframe: Timeframe,
    #[serde(default = "default_limit")]
    #[param(required = false)]
    limit: usize,
}

fn default_limit() -> usize {
    120
}

#[derive(Serialize, ToSchema)]
pub struct CandleList {
    candles: Vec<Candle>,
}

#[utoipa::path(get, path = "/candles", params(CandleQuery), responses(
    (status = 200, body = CandleList),
    (status = 400, body = ErrorBody),
    (status = 401, body = ErrorBody),
    (status = 500, body = ErrorBody),
))]
pub async fn list_candles(
    _user: AuthUser,
    State(state): State<AppState>,
    ApiQuery(query): ApiQuery<CandleQuery>,
) -> Result<Json<CandleList>, AppError> {
    if !(1..=1000).contains(&query.limit) {
        return Err(AppError::InvalidRequest(
            "limit must be from 1 to 1000".into(),
        ));
    }
    let candles = state.prices.candles(&query.symbol, query.limit).await;
    let candles = candles.ok_or_else(|| AppError::unknown_symbol(&query.symbol))?;
    Ok(Json(CandleList { candles }))
}
