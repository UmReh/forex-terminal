pub mod sim;

use std::fmt;

use chrono::{DateTime, Utc};
use rust_decimal::Decimal;

use crate::domain::types::{Side, Symbol};

// The id we give an order when we send it to a liquidity provider
pub type ClOrdId = String;

// Results of orders come through events(), because a real provider answers in its own time
#[async_trait::async_trait]
pub trait LiquidityProvider: Send + Sync {
    fn id(&self) -> &str;
    async fn connect(&self) -> Result<(), LpError>;
    async fn subscribe(&self, symbols: &[Symbol]) -> Result<(), LpError>;
    async fn send_order(&self, order: &LpOrder) -> Result<(), LpError>;
    // Part of the trait, but the API cannot cancel market orders yet
    #[allow(dead_code)]
    async fn cancel_order(&self, id: &ClOrdId) -> Result<(), LpError>;
    async fn order_status(&self, id: &ClOrdId) -> Result<(), LpError>;
    fn events(&self) -> tokio::sync::broadcast::Receiver<LpEvent>;
}

#[derive(Clone, Debug)]
pub struct LpOrder {
    pub id: ClOrdId,
    pub symbol: Symbol,
    pub side: Side,
    pub volume: Decimal,
    // The worst price we accept. Without it, any price will do.
    pub limit_price: Option<Decimal>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LpQuote {
    pub lp_id: String,
    pub symbol: Symbol,
    pub bid: Decimal,
    pub ask: Decimal,
    pub time: DateTime<Utc>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum LpEvent {
    Quote(LpQuote),
    Filled {
        id: ClOrdId,
        volume: Decimal,
        price: Decimal,
    },
    Rejected {
        id: ClOrdId,
    },
    Cancelled {
        id: ClOrdId,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum LpError {
    NotConnected,
    UnknownSymbol,
    UnknownOrder,
    DuplicateOrder,
}

impl fmt::Display for LpError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            Self::NotConnected => "not connected to the liquidity provider",
            Self::UnknownSymbol => "the liquidity provider does not know this symbol",
            Self::UnknownOrder => "the liquidity provider does not know this order",
            Self::DuplicateOrder => "the liquidity provider already has an order with this id",
        })
    }
}

impl std::error::Error for LpError {}
