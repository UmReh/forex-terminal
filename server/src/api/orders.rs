use axum::Json;
use axum::extract::{FromRequestParts, Path, State};
use axum::http::StatusCode;
use axum::http::request::Parts;
use serde::Serialize;
use utoipa::ToSchema;
use uuid::Uuid;

use super::AppState;
use super::auth::AuthUser;
use crate::domain::orders::{Account, Order, OrderAccepted, OrderRequest, Position};
use crate::error::{ApiJson, AppError, ErrorBody};

pub struct IdempotencyKey(Uuid);

impl FromRequestParts<AppState> for IdempotencyKey {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, _: &AppState) -> Result<Self, AppError> {
        let header = parts.headers.get("idempotency-key");
        let key = header.and_then(|value| Uuid::parse_str(value.to_str().ok()?).ok());
        key.map(Self)
            .ok_or_else(|| AppError::InvalidRequest("Idempotency-Key must be a UUID".into()))
    }
}

#[derive(Serialize, ToSchema)]
pub struct OrderList {
    orders: Vec<Order>,
}

#[derive(Serialize, ToSchema)]
pub struct PositionList {
    positions: Vec<Position>,
}

#[utoipa::path(post, path = "/orders", request_body = OrderRequest,
    params(("Idempotency-Key" = Uuid, Header)),
    responses(
        (status = 202, body = OrderAccepted),
        (status = 400, body = ErrorBody),
        (status = 401, body = ErrorBody),
        (status = 409, body = ErrorBody),
        (status = 422, body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn place_order(
    AuthUser(user_id): AuthUser,
    IdempotencyKey(key): IdempotencyKey,
    State(state): State<AppState>,
    ApiJson(request): ApiJson<OrderRequest>,
) -> Result<(StatusCode, Json<OrderAccepted>), AppError> {
    let accepted = state.trading.place(user_id, key, request).await?;
    Ok((StatusCode::ACCEPTED, Json(accepted)))
}

#[utoipa::path(get, path = "/orders", responses(
    (status = 200, body = OrderList),
    (status = 401, body = ErrorBody),
    (status = 500, body = ErrorBody),
))]
pub async fn list_orders(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
) -> Result<Json<OrderList>, AppError> {
    let orders = state.trading.orders(user_id).await?;
    Ok(Json(OrderList { orders }))
}

#[utoipa::path(get, path = "/orders/{order_id}", params(("order_id" = String, Path)), responses(
    (status = 200, body = Order),
    (status = 401, body = ErrorBody),
    (status = 404, body = ErrorBody),
    (status = 500, body = ErrorBody),
))]
pub async fn get_order(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path(order_id): Path<String>,
) -> Result<Json<Order>, AppError> {
    let order_id = known_id(&order_id)?;
    state.trading.order(user_id, order_id).await.map(Json)
}

#[utoipa::path(get, path = "/positions", responses(
    (status = 200, body = PositionList),
    (status = 401, body = ErrorBody),
    (status = 500, body = ErrorBody),
))]
pub async fn list_positions(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
) -> Result<Json<PositionList>, AppError> {
    let positions = state.trading.overview(user_id).await?.positions;
    Ok(Json(PositionList { positions }))
}

#[utoipa::path(post, path = "/positions/{position_id}/close",
    params(("position_id" = String, Path), ("Idempotency-Key" = Uuid, Header)),
    responses(
        (status = 202, body = OrderAccepted),
        (status = 400, body = ErrorBody),
        (status = 401, body = ErrorBody),
        (status = 404, body = ErrorBody),
        (status = 409, body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn close_position(
    AuthUser(user_id): AuthUser,
    IdempotencyKey(key): IdempotencyKey,
    State(state): State<AppState>,
    Path(position_id): Path<String>,
) -> Result<(StatusCode, Json<OrderAccepted>), AppError> {
    let position_id = known_id(&position_id)?;
    let accepted = state.trading.close(user_id, key, position_id).await?;
    Ok((StatusCode::ACCEPTED, Json(accepted)))
}

#[utoipa::path(get, path = "/account", responses(
    (status = 200, body = Account),
    (status = 401, body = ErrorBody),
    (status = 500, body = ErrorBody),
))]
pub async fn get_account(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
) -> Result<Json<Account>, AppError> {
    Ok(Json(state.trading.overview(user_id).await?.account))
}

// An id we could not have made belongs to nothing
fn known_id(id: &str) -> Result<Uuid, AppError> {
    Uuid::parse_str(id).map_err(|_| AppError::NotFound)
}
