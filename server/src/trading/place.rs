// From a request to an order at the provider

use rust_decimal::Decimal;
use sqlx::PgConnection;
use uuid::Uuid;

use super::{AccountRow, Trading, audit, change_status, parse_id};
use crate::domain::money::margin;
use crate::domain::orders::*;
use crate::domain::types::{Instrument, Side};
use crate::error::AppError;
use crate::lp::LpOrder;

struct NewOrder {
    account_id: Uuid,
    request: OrderRequest,
    closes_position_id: Option<Uuid>,
}

impl Trading {
    pub async fn place(
        &self,
        user_id: Uuid,
        key: Uuid,
        mut request: OrderRequest,
    ) -> Result<OrderAccepted, AppError> {
        let instrument = self.instrument(&request.symbol)?;
        check_request(&request, instrument)?;
        request.volume.rescale(instrument.volume_step.scale());
        let text = to_text(&request)?;

        let mut tx = self.db.begin().await?;
        let account = lock_account(&mut tx, user_id).await?;
        let account_id = account.account_id;
        if let Some(order_id) = find_earlier(&mut tx, account_id, key, &text).await? {
            return Ok(accepted(order_id));
        }
        let quote = self.prices.fresh(&request.symbol).await;
        let price = quote
            .ok_or(AppError::PriceUnavailable)?
            .price_for(request.side);
        self.check_margin(&mut tx, account, &request, price).await?;

        let limit_price = self.limit_price(&request, instrument, price);
        let order = NewOrder {
            account_id,
            request,
            closes_position_id: None,
        };
        let lp_order = save_order(&mut tx, order, limit_price).await?;
        remember_key(&mut tx, account_id, key, &text, &lp_order).await?;
        tx.commit().await?;
        self.send(lp_order).await
    }

    pub async fn close(
        &self,
        user_id: Uuid,
        key: Uuid,
        position_id: Uuid,
    ) -> Result<OrderAccepted, AppError> {
        let text = format!("close {position_id}");
        let mut tx = self.db.begin().await?;
        let account_id = lock_account(&mut tx, user_id).await?.account_id;
        if let Some(order_id) = find_earlier(&mut tx, account_id, key, &text).await? {
            return Ok(accepted(order_id));
        }
        let position = find_closable(&mut tx, account_id, position_id).await?;

        let request = OrderRequest {
            symbol: position.symbol,
            side: position.side.opposite(),
            kind: OrderType::Market,
            volume: position.volume,
            max_slippage_points: None,
            stop_loss: None,
            take_profit: None,
        };
        let order = NewOrder {
            account_id,
            request,
            closes_position_id: Some(position_id),
        };
        let lp_order = save_order(&mut tx, order, None).await?;
        remember_key(&mut tx, account_id, key, &text, &lp_order).await?;
        tx.commit().await?;
        self.send(lp_order).await
    }

    // Orders on their way count too. Once the provider fills one we cannot refuse it.
    async fn check_margin(
        &self,
        db: &mut PgConnection,
        account: AccountRow,
        request: &OrderRequest,
        price: Decimal,
    ) -> Result<(), AppError> {
        let leverage = account.leverage;
        let pending: Vec<Order> = sqlx::query_as(
            "SELECT * FROM orders WHERE account_id = $1 AND closes_position_id IS NULL
             AND status NOT IN ('filled', 'rejected', 'cancelled')",
        )
        .bind(account.account_id)
        .fetch_all(&mut *db)
        .await?;

        let mut needed = margin(
            self.instrument(&request.symbol)?,
            request.volume,
            price,
            leverage,
        )?;
        for order in pending {
            let quote = self.prices.latest(&order.symbol).await;
            let price = quote
                .ok_or(AppError::PriceUnavailable)?
                .price_for(order.side);
            needed += margin(
                self.instrument(&order.symbol)?,
                order.volume,
                price,
                leverage,
            )?;
        }
        let free = self.value_account(db, account).await?.account.free_margin;
        if needed > free {
            return Err(AppError::InsufficientMargin);
        }
        Ok(())
    }

    // The provider works with prices before our markup
    fn limit_price(
        &self,
        request: &OrderRequest,
        pair: &Instrument,
        price: Decimal,
    ) -> Option<Decimal> {
        let digits = pair.digits.unsigned_abs();
        let slippage = Decimal::new(request.max_slippage_points?.into(), digits);
        let markup = self.prices.markup(digits);
        Some(match request.side {
            Side::Buy => price + slippage - markup,
            Side::Sell => price - slippage + markup,
        })
    }

    // The order is already saved as sent. If we stop here, check_overdue finds out what happened.
    async fn send(&self, order: LpOrder) -> Result<OrderAccepted, AppError> {
        let order_id = parse_id(&order.id)?;
        if let Err(error) = self.lp.send_order(&order).await {
            tracing::warn!(order.id, %error, "sending an order failed");
            self.ask_provider(order_id).await?;
        }
        Ok(accepted(order_id))
    }
}

fn check_request(request: &OrderRequest, instrument: &Instrument) -> Result<(), AppError> {
    let Instrument {
        min_volume,
        max_volume,
        volume_step,
        ..
    } = instrument;
    let volume = request.volume;
    if volume < *min_volume || volume > *max_volume || !(volume % volume_step).is_zero() {
        return Err(AppError::InvalidRequest(format!(
            "volume must be {min_volume} to {max_volume} lots, in steps of {volume_step}"
        )));
    }
    if request.max_slippage_points.is_some_and(|points| points < 0) {
        return Err(AppError::InvalidRequest(
            "max_slippage_points cannot be negative".into(),
        ));
    }
    let mut levels = [request.stop_loss, request.take_profit]
        .into_iter()
        .flatten();
    if levels.any(|price| price <= Decimal::ZERO) {
        let problem = "stop_loss and take_profit must be above zero";
        return Err(AppError::InvalidRequest(problem.into()));
    }
    Ok(())
}

fn accepted(order_id: Uuid) -> OrderAccepted {
    OrderAccepted {
        order_id,
        status: OrderStatus::Sent,
    }
}

fn to_text(request: &OrderRequest) -> Result<String, AppError> {
    serde_json::to_string(request).map_err(|error| AppError::Internal(error.to_string()))
}

async fn lock_account(db: &mut PgConnection, user_id: Uuid) -> Result<AccountRow, AppError> {
    let account = sqlx::query_as("SELECT * FROM accounts WHERE user_id = $1 FOR UPDATE");
    Ok(account.bind(user_id).fetch_one(db).await?)
}

// A repeated key returns the first order instead of placing a second one
async fn find_earlier(
    db: &mut PgConnection,
    account_id: Uuid,
    key: Uuid,
    request: &str,
) -> Result<Option<Uuid>, AppError> {
    let earlier: Option<(String, Uuid)> = sqlx::query_as(
        "SELECT request, order_id FROM idempotency_keys WHERE account_id = $1 AND key = $2",
    )
    .bind(account_id)
    .bind(key)
    .fetch_optional(db)
    .await?;
    match earlier {
        Some((first, _)) if first != request => Err(AppError::KeyReused),
        earlier => Ok(earlier.map(|(_, order_id)| order_id)),
    }
}

async fn remember_key(
    db: &mut PgConnection,
    account_id: Uuid,
    key: Uuid,
    request: &str,
    order: &LpOrder,
) -> Result<(), AppError> {
    sqlx::query(
        "INSERT INTO idempotency_keys (account_id, key, request, order_id) VALUES ($1, $2, $3, $4)",
    )
    .bind(account_id)
    .bind(key)
    .bind(request)
    .bind(parse_id(&order.id)?)
    .execute(db)
    .await?;
    Ok(())
}

async fn find_closable(
    db: &mut PgConnection,
    account_id: Uuid,
    position_id: Uuid,
) -> Result<Position, AppError> {
    let position: Option<Position> =
        sqlx::query_as("SELECT * FROM positions WHERE position_id = $1 AND account_id = $2")
            .bind(position_id)
            .bind(account_id)
            .fetch_optional(&mut *db)
            .await?;
    let position = position.ok_or(AppError::NotFound)?;
    let closing: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM orders WHERE closes_position_id = $1
         AND status NOT IN ('rejected', 'cancelled'))",
    )
    .bind(position_id)
    .fetch_one(db)
    .await?;
    if closing {
        return Err(AppError::PositionClosed);
    }
    Ok(position)
}

// Saved as sent before it is sent, so a crash in between cannot hide an order from us
async fn save_order(
    db: &mut PgConnection,
    order: NewOrder,
    limit_price: Option<Decimal>,
) -> Result<LpOrder, AppError> {
    let NewOrder {
        account_id,
        request,
        closes_position_id,
    } = order;
    let order_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO orders (order_id, account_id, symbol, side, type, volume, status,
         max_slippage_points, stop_loss, take_profit, closes_position_id)
         VALUES ($1, $2, $3, $4, $5, $6, 'created', $7, $8, $9, $10)",
    )
    .bind(order_id)
    .bind(account_id)
    .bind(&request.symbol)
    .bind(request.side)
    .bind(request.kind)
    .bind(request.volume)
    .bind(request.max_slippage_points)
    .bind(request.stop_loss)
    .bind(request.take_profit)
    .bind(closes_position_id)
    .execute(&mut *db)
    .await?;
    audit(db, order_id, OrderStatus::Created).await?;
    change_status(db, order_id, OrderStatus::Sent).await?;
    Ok(LpOrder {
        id: order_id.to_string(),
        symbol: request.symbol,
        side: request.side,
        volume: request.volume,
        limit_price,
    })
}
