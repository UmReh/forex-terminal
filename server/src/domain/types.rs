use rust_decimal::Decimal;
use serde::Serialize;
use sqlx::FromRow;
use utoipa::ToSchema;

// rust_decimal turns into a JSON string, as the contract asks
#[derive(Serialize, FromRow, ToSchema)]
pub struct Instrument {
    pub symbol: String,
    pub base_currency: String,
    pub quote_currency: String,
    pub digits: i32,
    pub contract_size: Decimal,
    pub min_volume: Decimal,
    pub max_volume: Decimal,
    pub volume_step: Decimal,
}
