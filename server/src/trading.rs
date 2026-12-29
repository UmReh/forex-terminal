// Orders, positions and money. Everything that changes an account locks its row first, so two
// requests can never spend the same margin or close the same position.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use rust_decimal::Decimal;
use sqlx::{FromRow, PgConnection, PgPool};
use tokio::sync::broadcast;
use tokio::sync::broadcast::error::RecvError;
use tokio::time::sleep;
use uuid::Uuid;

use crate::domain::money::{margin, pnl, to_cents};
use crate::domain::orders::*;
use crate::domain::types::{Instrument, Side, Symbol};
use crate::error::AppError;
use crate::lp::{LiquidityProvider, LpError, LpEvent, LpOrder};
use crate::prices::Prices;

const CHECK_EVERY: Duration = Duration::from_secs(1);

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

#[derive(FromRow)]
struct LockedOrder {
    #[sqlx(flatten)]
    order: Order,
    user_id: Uuid,
}

struct NewOrder {
    account_id: Uuid,
    request: OrderRequest,
    closes_position_id: Option<Uuid>,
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

    // Reading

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

    // Placing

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

    // Results from the provider

    pub async fn follow(&self, mut events: broadcast::Receiver<LpEvent>) {
        loop {
            match events.recv().await {
                Ok(event) => {
                    if let Err(error) = self.apply(event).await {
                        tracing::error!(?error, "could not process a provider event");
                    }
                }
                // check_overdue asks again for any result we missed
                Err(RecvError::Lagged(missed)) => tracing::warn!(missed, "missed provider events"),
                Err(RecvError::Closed) => return,
            }
        }
    }

    pub async fn apply(&self, event: LpEvent) -> Result<(), AppError> {
        match event {
            LpEvent::Quote(_) => Ok(()),
            LpEvent::Filled { id, volume, price } => self.fill(parse_id(&id)?, volume, price).await,
            LpEvent::Rejected { id } => self.finish(parse_id(&id)?, OrderStatus::Rejected).await,
            LpEvent::Cancelled { id } => self.finish(parse_id(&id)?, OrderStatus::Cancelled).await,
        }
    }

    async fn fill(
        &self,
        order_id: Uuid,
        volume: Decimal,
        lp_price: Decimal,
    ) -> Result<(), AppError> {
        let mut tx = self.db.begin().await?;
        let LockedOrder { order, user_id } = lock_order(&mut tx, order_id).await?;
        if order.status == OrderStatus::Filled {
            return Ok(()); // The provider repeats its answer when we ask twice
        }
        if !order.status.can_become(OrderStatus::Filled) {
            let problem = format!(
                "order {order_id} was filled after it became {:?}",
                order.status
            );
            return Err(AppError::Internal(problem));
        }
        // shortcut: whole fills only, add partial fills with the first provider that sends them
        if volume != order.volume {
            return Err(AppError::Internal(format!(
                "order {order_id} was partly filled"
            )));
        }

        let markup = self
            .prices
            .markup(self.instrument(&order.symbol)?.digits.unsigned_abs());
        let price = match order.side {
            Side::Buy => lp_price + markup,
            Side::Sell => lp_price - markup,
        };
        save_execution(&mut tx, &order, price, lp_price).await?;
        let order = change_status(&mut tx, order_id, OrderStatus::Filled).await?;
        let position = match order.closes_position_id {
            None => self.open_position(&mut tx, &order, price).await?,
            Some(id) => self.close_position(&mut tx, id, price).await?,
        };
        tx.commit().await?;
        self.publish(user_id, order, Some(position)).await
    }

    async fn open_position(
        &self,
        db: &mut PgConnection,
        order: &Order,
        price: Decimal,
    ) -> Result<Position, AppError> {
        let mut position = sqlx::query_as(
            "INSERT INTO positions (position_id, account_id, symbol, side, volume, open_price, status)
             VALUES ($1, $2, $3, $4, $5, $6, 'open') RETURNING *",
        )
        .bind(Uuid::new_v4())
        .bind(order.account_id)
        .bind(&order.symbol)
        .bind(order.side)
        .bind(order.volume)
        .bind(price)
        .fetch_one(db)
        .await?;
        self.value_position(&mut position).await?;
        Ok(position)
    }

    async fn close_position(
        &self,
        db: &mut PgConnection,
        position_id: Uuid,
        price: Decimal,
    ) -> Result<Position, AppError> {
        let mut position: Position = sqlx::query_as(
            "UPDATE positions SET status = 'closed', close_price = $2, closed_at = now()
             WHERE position_id = $1 AND status = 'open' RETURNING *",
        )
        .bind(position_id)
        .bind(price)
        .fetch_one(&mut *db)
        .await?;

        let pair = self.instrument(&position.symbol)?;
        let result = pnl(
            pair,
            position.side,
            position.volume,
            position.open_price,
            price,
        )?;
        sqlx::query(
            "INSERT INTO ledger (account_id, amount, reason, position_id)
             SELECT account_id, $2, 'trade', position_id FROM positions WHERE position_id = $1",
        )
        .bind(position_id)
        .bind(result)
        .execute(db)
        .await?;

        position.current_price = price;
        position.unrealized_pnl = to_cents(Decimal::ZERO); // The result is in the balance now
        Ok(position)
    }

    async fn finish(&self, order_id: Uuid, status: OrderStatus) -> Result<(), AppError> {
        let mut tx = self.db.begin().await?;
        let LockedOrder { order, user_id } = lock_order(&mut tx, order_id).await?;
        if !order.status.can_become(status) {
            return Ok(());
        }
        let order = change_status(&mut tx, order_id, status).await?;
        tx.commit().await?;
        self.publish(user_id, order, None).await
    }

    async fn publish(
        &self,
        user_id: Uuid,
        order: Order,
        position: Option<Position>,
    ) -> Result<(), AppError> {
        let account = self.overview(user_id).await?.account;
        // Fails only when no client is connected
        _ = self.updates.send(Update {
            user_id,
            order,
            position,
            account,
        });
        Ok(())
    }

    // Orders without an answer

    pub async fn watch(&self) {
        loop {
            sleep(CHECK_EVERY).await;
            if let Err(error) = self.check_overdue().await {
                tracing::error!(?error, "could not check overdue orders");
            }
        }
    }

    // Asks what happened and never sends again, because the first one may have filled. This also
    // settles orders that were on their way when the server stopped.
    pub async fn check_overdue(&self) -> Result<(), AppError> {
        let overdue: Vec<Uuid> = sqlx::query_scalar(
            "SELECT order_id FROM orders WHERE status IN ('sent', 'accepted', 'unknown')
             AND created_at < now() - interval '5 seconds'",
        )
        .fetch_all(&self.db)
        .await?;
        for order_id in overdue {
            self.finish(order_id, OrderStatus::Unknown).await?;
            self.ask_provider(order_id).await?;
        }
        Ok(())
    }

    // A known order is answered through events()
    async fn ask_provider(&self, order_id: Uuid) -> Result<(), AppError> {
        match self.lp.order_status(&order_id.to_string()).await {
            Ok(()) => Ok(()),
            // It never arrived, so it cannot fill
            Err(LpError::UnknownOrder) => self.finish(order_id, OrderStatus::Rejected).await,
            Err(error) => {
                tracing::warn!(%order_id, %error, "could not ask for an order status");
                Ok(())
            }
        }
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

fn parse_id(id: &str) -> Result<Uuid, AppError> {
    Uuid::parse_str(id).map_err(|_| AppError::Internal(format!("{id} is not one of our order ids")))
}

async fn lock_account(db: &mut PgConnection, user_id: Uuid) -> Result<AccountRow, AppError> {
    let account = sqlx::query_as("SELECT * FROM accounts WHERE user_id = $1 FOR UPDATE");
    Ok(account.bind(user_id).fetch_one(db).await?)
}

async fn lock_order(db: &mut PgConnection, order_id: Uuid) -> Result<LockedOrder, AppError> {
    let order = sqlx::query_as(
        "SELECT o.*, a.user_id FROM orders o JOIN accounts a ON a.account_id = o.account_id
         WHERE o.order_id = $1 FOR UPDATE",
    );
    Ok(order.bind(order_id).fetch_one(db).await?)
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

async fn save_execution(
    db: &mut PgConnection,
    order: &Order,
    price: Decimal,
    lp_price: Decimal,
) -> Result<(), AppError> {
    sqlx::query(
        "INSERT INTO executions (order_id, volume, price, lp_price) VALUES ($1, $2, $3, $4)",
    )
    .bind(order.order_id)
    .bind(order.volume)
    .bind(price)
    .bind(lp_price)
    .execute(&mut *db)
    .await?;
    sqlx::query("UPDATE orders SET filled_volume = volume, avg_price = $2 WHERE order_id = $1")
        .bind(order.order_id)
        .bind(price)
        .execute(db)
        .await?;
    Ok(())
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
