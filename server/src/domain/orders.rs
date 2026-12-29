use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use utoipa::ToSchema;
use uuid::Uuid;

use super::types::Side;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, sqlx::Type, ToSchema)]
#[serde(rename_all = "snake_case")]
#[sqlx(type_name = "text", rename_all = "snake_case")]
pub enum OrderType {
    Market,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, sqlx::Type, ToSchema)]
#[serde(rename_all = "snake_case")]
#[sqlx(type_name = "text", rename_all = "snake_case")]
pub enum OrderStatus {
    Created,
    Sent,
    Accepted,
    PartiallyFilled,
    Filled,
    Rejected,
    Cancelled,
    // The provider did not answer in time, so it may or may not have filled
    Unknown,
}

impl OrderStatus {
    pub fn can_become(self, next: Self) -> bool {
        use OrderStatus::*;
        match self {
            Created => next == Sent,
            Sent => !matches!(next, Created | Sent),
            Accepted => !matches!(next, Created | Sent | Accepted),
            PartiallyFilled => matches!(next, Filled | Cancelled | Unknown),
            Unknown => !matches!(next, Created | Sent | Unknown),
            Filled | Rejected | Cancelled => false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, sqlx::Type, ToSchema)]
#[serde(rename_all = "snake_case")]
#[sqlx(type_name = "text", rename_all = "snake_case")]
pub enum PositionStatus {
    Open,
    Closed,
}

// Decimals must arrive as strings: a JSON number may already have lost digits
#[derive(Clone, Debug, Serialize, Deserialize, ToSchema)]
pub struct OrderRequest {
    pub symbol: String,
    pub side: Side,
    #[serde(rename = "type")]
    pub kind: OrderType,
    #[serde(with = "rust_decimal::serde::str")]
    pub volume: Decimal,
    #[schema(nullable = false)]
    pub max_slippage_points: Option<i32>,
    #[serde(default, with = "rust_decimal::serde::str_option")]
    #[schema(nullable = false)]
    pub stop_loss: Option<Decimal>,
    #[serde(default, with = "rust_decimal::serde::str_option")]
    #[schema(nullable = false)]
    pub take_profit: Option<Decimal>,
}

#[derive(Debug, PartialEq, Serialize, ToSchema)]
pub struct OrderAccepted {
    pub order_id: Uuid,
    pub status: OrderStatus,
}

#[derive(Clone, Debug, Serialize, FromRow, ToSchema)]
pub struct Order {
    pub order_id: Uuid,
    #[serde(skip)]
    pub account_id: Uuid,
    #[serde(skip)]
    pub closes_position_id: Option<Uuid>,
    pub symbol: String,
    pub side: Side,
    #[serde(rename = "type")]
    #[sqlx(rename = "type")]
    pub kind: OrderType,
    pub volume: Decimal,
    pub status: OrderStatus,
    pub filled_volume: Decimal,
    #[schema(required)]
    pub avg_price: Option<Decimal>,
    #[schema(required)]
    pub max_slippage_points: Option<i32>,
    #[schema(required)]
    pub stop_loss: Option<Decimal>,
    #[schema(required)]
    pub take_profit: Option<Decimal>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Clone, Debug, Serialize, FromRow, ToSchema)]
pub struct Position {
    pub position_id: Uuid,
    pub symbol: String,
    pub side: Side,
    pub volume: Decimal,
    pub open_price: Decimal,
    // Not in the database: these two follow the latest quote
    #[sqlx(default)]
    pub current_price: Decimal,
    #[sqlx(default)]
    pub unrealized_pnl: Decimal,
    pub status: PositionStatus,
    pub opened_at: DateTime<Utc>,
}

#[derive(Clone, Debug, Serialize, ToSchema)]
pub struct Account {
    pub account_id: Uuid,
    pub currency: String,
    pub leverage: i32,
    pub balance: Decimal,
    pub equity: Decimal,
    pub margin: Decimal,
    pub free_margin: Decimal,
}

#[cfg(test)]
mod tests {
    use super::OrderStatus::*;

    #[test]
    fn orders_only_move_forward() {
        let all = [
            Created,
            Sent,
            Accepted,
            PartiallyFilled,
            Filled,
            Rejected,
            Cancelled,
            Unknown,
        ];
        for finished in [Filled, Rejected, Cancelled] {
            assert!(all.iter().all(|&next| !finished.can_become(next)));
        }
        for status in all {
            assert!(!status.can_become(status));
            assert!(!status.can_become(Created));
            assert_eq!(status.can_become(Sent), status == Created);
        }
        // A late answer settles an unknown order
        assert!(Sent.can_become(Unknown));
        assert!(Unknown.can_become(Filled) && Unknown.can_become(Rejected));
        assert!(!PartiallyFilled.can_become(Rejected));
    }
}
