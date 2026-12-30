// Orders, positions and money. Everything that changes an account locks its row first, so two
// requests can never spend the same margin or close the same position.

mod place;
mod results;

use std::collections::HashMap;
use std::sync::Arc;

use rust_decimal::Decimal;
use sqlx::{FromRow, PgConnection, PgPool};
use tokio::sync::broadcast;
use uuid::Uuid;

use crate::domain::money::{margin, pnl, to_cents};
use crate::domain::orders::*;
use crate::domain::types::{Instrument, Symbol};
use crate::error::AppError;
use crate::lp::LiquidityProvider;
use crate::prices::Prices;

pub struct Trading {
    db: PgPool,
    prices: Arc<Prices>,
    lp: Arc<dyn LiquidityProvider>,
    instruments: HashMap<Symbol, Instrument>,
    updates: broadcast::Sender<Update>,
}

#[derive(Clone)]
pub struct Update {
    pub user_id: Uuid,
    pub order: Order,
    pub position: Option<Position>,
    pub account: Account,
}

pub struct Overview {
    pub account: Account,
    pub positions: Vec<Position>,
}

#[derive(FromRow)]
struct AccountRow {
    account_id: Uuid,
    currency: String,
    leverage: i32,
}

impl Trading {
    pub fn new(
        db: PgPool,
        prices: Arc<Prices>,
        lp: Arc<dyn LiquidityProvider>,
        instruments: &[Instrument],
    ) -> Self {
        let by_symbol = |i: &Instrument| (i.symbol.clone(), i.clone());
        Self {
            db,
            prices,
            lp,
            instruments: instruments.iter().map(by_symbol).collect(),
            updates: broadcast::channel(1024).0,
        }
    }

    pub fn updates(&self) -> broadcast::Receiver<Update> {
        self.updates.subscribe()
    }

    pub async fn overview(&self, user_id: Uuid) -> Result<Overview, AppError> {
        // Balance and positions must come from the same moment
        let begin = "BEGIN ISOLATION LEVEL REPEATABLE READ";
        let mut tx = self.db.begin_with(begin).await?;
        let account = sqlx::query_as("SELECT * FROM accounts WHERE user_id = $1")
            .bind(user_id)
            .fetch_one(&mut *tx)
            .await?;
        self.value_account(&mut tx, account).await
    }

    pub async fn orders(&self, user_id: Uuid) -> Result<Vec<Order>, AppError> {
        let orders = sqlx::query_as(
            "SELECT o.* FROM orders o JOIN accounts a USING (account_id)
             WHERE a.user_id = $1 ORDER BY o.created_at DESC LIMIT 100",
        );
        Ok(orders.bind(user_id).fetch_all(&self.db).await?)
    }

    pub async fn order(&self, user_id: Uuid, order_id: Uuid) -> Result<Order, AppError> {
        let order = sqlx::query_as(
            "SELECT o.* FROM orders o JOIN accounts a USING (account_id)
             WHERE a.user_id = $1 AND o.order_id = $2",
        );
        let order = order.bind(user_id).bind(order_id);
        order
            .fetch_optional(&self.db)
            .await?
            .ok_or(AppError::NotFound)
    }

    async fn value_account(
        &self,
        db: &mut PgConnection,
        account: AccountRow,
    ) -> Result<Overview, AppError> {
        let balance: Decimal =
            sqlx::query_scalar("SELECT COALESCE(SUM(amount), 0) FROM ledger WHERE account_id = $1")
                .bind(account.account_id)
                .fetch_one(&mut *db)
                .await?;
        let mut positions: Vec<Position> = sqlx::query_as(
            "SELECT * FROM positions WHERE account_id = $1 AND status = 'open' ORDER BY opened_at",
        )
        .bind(account.account_id)
        .fetch_all(db)
        .await?;

        let (mut equity, mut used) = (balance, Decimal::ZERO);
        for position in &mut positions {
            self.value_position(position).await?;
            equity += position.unrealized_pnl;
            let pair = self.instrument(&position.symbol)?;
            used += margin(pair, position.volume, position.open_price, account.leverage)?;
        }
        let account = Account {
            account_id: account.account_id,
            currency: account.currency,
            leverage: account.leverage,
            balance: to_cents(balance),
            equity: to_cents(equity),
            margin: to_cents(used),
            free_margin: to_cents(equity - used),
        };
        Ok(Overview { account, positions })
    }

    // Closing a buy means selling, so its current price is the bid
    async fn value_position(&self, position: &mut Position) -> Result<(), AppError> {
        let quote = self.prices.latest(&position.symbol).await;
        let price = quote
            .ok_or(AppError::PriceUnavailable)?
            .price_for(position.side.opposite());
        let pair = self.instrument(&position.symbol)?;
        position.current_price = price;
        position.unrealized_pnl = pnl(
            pair,
            position.side,
            position.volume,
            position.open_price,
            price,
        )?;
        Ok(())
    }

    fn instrument(&self, symbol: &str) -> Result<&Instrument, AppError> {
        let instrument = self.instruments.get(symbol);
        instrument.ok_or_else(|| AppError::unknown_symbol(symbol))
    }
}

fn parse_id(id: &str) -> Result<Uuid, AppError> {
    Uuid::parse_str(id).map_err(|_| AppError::Internal(format!("{id} is not one of our order ids")))
}

async fn change_status(
    db: &mut PgConnection,
    order_id: Uuid,
    status: OrderStatus,
) -> Result<Order, AppError> {
    let order = sqlx::query_as(
        "UPDATE orders SET status = $2, updated_at = now() WHERE order_id = $1 RETURNING *",
    )
    .bind(order_id)
    .bind(status)
    .fetch_one(&mut *db)
    .await?;
    audit(db, order_id, status).await?;
    Ok(order)
}

async fn audit(db: &mut PgConnection, order_id: Uuid, status: OrderStatus) -> Result<(), AppError> {
    sqlx::query("INSERT INTO audit_log (order_id, status) VALUES ($1, $2)")
        .bind(order_id)
        .bind(status)
        .execute(db)
        .await?;
    Ok(())
}
