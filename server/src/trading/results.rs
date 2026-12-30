// From the provider's answer to a position and money

use std::time::Duration;

use rust_decimal::Decimal;
use sqlx::{FromRow, PgConnection};
use tokio::sync::broadcast;
use tokio::sync::broadcast::error::RecvError;
use tokio::time::sleep;
use uuid::Uuid;

use super::{Trading, Update, change_status, parse_id};
use crate::domain::money::{pnl, to_cents};
use crate::domain::orders::*;
use crate::domain::types::Side;
use crate::error::AppError;
use crate::lp::{LpError, LpEvent};

const CHECK_EVERY: Duration = Duration::from_secs(1);

#[derive(FromRow)]
struct LockedOrder {
    #[sqlx(flatten)]
    order: Order,
    user_id: Uuid,
}

impl Trading {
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
        // Whole fills only: the simulator never fills part of an order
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
    pub(super) async fn ask_provider(&self, order_id: Uuid) -> Result<(), AppError> {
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

async fn lock_order(db: &mut PgConnection, order_id: Uuid) -> Result<LockedOrder, AppError> {
    let order = sqlx::query_as(
        "SELECT o.*, a.user_id FROM orders o JOIN accounts a ON a.account_id = o.account_id
         WHERE o.order_id = $1 FOR UPDATE",
    );
    Ok(order.bind(order_id).fetch_one(db).await?)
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
