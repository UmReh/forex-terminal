// Live updates. The messages are described in docs/websocket.md.

use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::time::Duration;

use axum::extract::State;
use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade};
use axum::response::Response;
use jsonwebtoken::get_current_timestamp;
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::sync::broadcast::error::RecvError;
use tokio::time::{Interval, MissedTickBehavior, interval, sleep, timeout};
use uuid::Uuid;

use super::AppState;
use super::auth::Claims;
use crate::domain::types::{Quote, Symbol, now};
use crate::error::AppError;
use crate::trading::{Overview, Update};

const TOKEN_REFUSED: u16 = 4401;
const AUTH_TIMEOUT: Duration = Duration::from_secs(10);
const DEFAULT_RATE_MS: u64 = 250;
const FASTEST_RATE_MS: u64 = 100;
const VALUES_RATE: Duration = Duration::from_secs(1);
const LARGEST_MESSAGE: usize = 16 * 1024;

#[derive(Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
enum ClientMessage {
    Auth { access_token: String },
    Subscribe(Subscription),
}

// The client may also send last_seq. We always answer with a full snapshot, so it is not needed.
#[derive(Deserialize)]
struct Subscription {
    symbols: Vec<Symbol>,
    #[serde(default = "default_rate")]
    rate_ms: u64,
}

fn default_rate() -> u64 {
    DEFAULT_RATE_MS
}

pub async fn connect(upgrade: WebSocketUpgrade, State(state): State<AppState>) -> Response {
    upgrade
        .max_message_size(LARGEST_MESSAGE)
        .on_upgrade(async move |socket| Client::new(socket, state).run().await)
}

fn every(gap: Duration) -> Interval {
    let mut interval = interval(gap);
    // After a pause, do not catch up with a burst
    interval.set_missed_tick_behavior(MissedTickBehavior::Delay);
    interval
}

// The connection is gone, so there is nobody left to tell
struct Disconnected;

struct Client {
    user_id: Uuid,
    socket: WebSocket,
    state: AppState,
    symbols: Vec<Symbol>,
    // The newest quote of each symbol that was not sent yet
    waiting: HashMap<Symbol, Quote>,
}

impl Client {
    fn new(socket: WebSocket, state: AppState) -> Self {
        Self {
            user_id: Uuid::nil(),
            socket,
            state,
            symbols: Vec::new(),
            waiting: HashMap::new(),
        }
    }

    async fn run(mut self) {
        let Some(claims) = self.authenticate().await else {
            return self.close_refused().await;
        };
        _ = self.serve(claims).await;
    }

    async fn authenticate(&mut self) -> Option<Claims> {
        let first = timeout(AUTH_TIMEOUT, self.socket.recv())
            .await
            .ok()??
            .ok()?;
        match serde_json::from_str(first.to_text().ok()?).ok()? {
            ClientMessage::Auth { access_token } => self.state.jwt.verify(&access_token).ok(),
            ClientMessage::Subscribe(_) => None,
        }
    }

    async fn close_refused(mut self) {
        let reason = "access token is missing, invalid or expired".into();
        let frame = CloseFrame {
            code: TOKEN_REFUSED,
            reason,
        };
        _ = self.socket.send(Message::Close(Some(frame))).await;
    }

    async fn serve(mut self, claims: Claims) -> Result<(), Disconnected> {
        self.user_id = claims.sub;
        let mut quotes = self.state.prices.updates();
        let mut updates = self.state.trading.updates();
        let mut send_quotes = every(Duration::from_millis(DEFAULT_RATE_MS));
        let mut send_values = every(VALUES_RATE);
        let seconds_left = claims.exp.saturating_sub(get_current_timestamp());
        let expired = sleep(Duration::from_secs(seconds_left));
        tokio::pin!(expired);

        loop {
            tokio::select! {
                message = self.socket.recv() => {
                    if let Some(rate) = self.on_message(message).await? {
                        send_quotes = every(rate);
                    }
                }
                Ok(quote) = quotes.recv() => {
                    if self.symbols.contains(&quote.symbol) {
                        self.waiting.insert(quote.symbol.clone(), quote);
                    }
                }
                update = updates.recv() => match update {
                    Ok(update) if update.user_id == self.user_id => self.send_update(update).await?,
                    Ok(_) => {}
                    Err(RecvError::Lagged(_)) => self.send_snapshot().await?,
                    Err(RecvError::Closed) => return Ok(()),
                },
                _ = send_quotes.tick() => {
                    for quote in std::mem::take(&mut self.waiting).into_values() {
                        self.send("quote", quote).await?;
                    }
                }
                _ = send_values.tick() => self.send_values().await?,
                () = &mut expired => {
                    self.close_refused().await;
                    return Ok(());
                }
            }
        }
    }

    // Returns the new time between quotes after a subscribe
    async fn on_message(
        &mut self,
        message: Option<Result<Message, axum::Error>>,
    ) -> Result<Option<Duration>, Disconnected> {
        match message {
            Some(Ok(Message::Text(text))) => match self.subscribe(&text).await {
                Ok(rate) => {
                    self.send_snapshot().await?;
                    Ok(Some(rate))
                }
                Err(error) => {
                    self.send_error(error).await?;
                    Ok(None)
                }
            },
            Some(Ok(Message::Close(_)) | Err(_)) | None => Err(Disconnected),
            Some(Ok(_)) => Ok(None),
        }
    }

    // Returns how long to wait between quotes
    async fn subscribe(&mut self, text: &str) -> Result<Duration, AppError> {
        let message =
            serde_json::from_str(text).map_err(|e| AppError::InvalidRequest(e.to_string()))?;
        let ClientMessage::Subscribe(subscription) = message else {
            return Err(AppError::InvalidRequest("already logged in".into()));
        };
        for symbol in &subscription.symbols {
            if self.state.prices.candles(symbol, 0).await.is_none() {
                return Err(AppError::unknown_symbol(symbol));
            }
        }
        self.symbols = subscription.symbols;
        Ok(Duration::from_millis(
            subscription.rate_ms.max(FASTEST_RATE_MS),
        ))
    }

    async fn send_snapshot(&mut self) -> Result<(), Disconnected> {
        self.waiting.clear();
        let mut quotes = Vec::new();
        for symbol in &self.symbols {
            quotes.extend(self.state.prices.latest(symbol).await);
        }
        let trading = self.state.trading.clone();
        let loaded = tokio::try_join!(trading.orders(self.user_id), trading.overview(self.user_id));
        match loaded {
            Ok((orders, Overview { account, positions })) => {
                let data = json!({
                    "quotes": quotes,
                    "orders": orders,
                    "positions": positions,
                    "account": account,
                });
                self.send("snapshot", data).await
            }
            Err(error) => self.send_error(error).await,
        }
    }

    async fn send_update(&mut self, update: Update) -> Result<(), Disconnected> {
        let Update {
            order,
            position,
            account,
            ..
        } = update;
        let order = json!({
            "order_id": order.order_id,
            "status": order.status,
            "filled_volume": order.filled_volume,
            "avg_price": order.avg_price,
        });
        self.send("order.updated", order).await?;
        if let Some(position) = position {
            self.send("position.updated", position).await?;
        }
        self.send("account.updated", account).await
    }

    // shortcut: one database read per client per second, keep positions in memory for many clients
    async fn send_values(&mut self) -> Result<(), Disconnected> {
        let Overview { account, positions } = match self.state.trading.overview(self.user_id).await
        {
            Ok(overview) => overview,
            Err(error) => {
                tracing::error!(?error, "could not value an account");
                return Ok(());
            }
        };
        if positions.is_empty() {
            return Ok(());
        }
        for position in positions {
            self.send("position.updated", position).await?;
        }
        self.send("account.updated", account).await
    }

    async fn send_error(&mut self, error: AppError) -> Result<(), Disconnected> {
        self.send("error", error.into_detail().1).await
    }

    async fn send(&mut self, kind: &str, data: impl Serialize) -> Result<(), Disconnected> {
        // One counter for all connections, so seq also goes up after a reconnect
        let seq = self.state.last_seq.fetch_add(1, Ordering::Relaxed) + 1;
        let message = json!({ "type": kind, "seq": seq, "ts": now(), "data": data });
        let sent = self
            .socket
            .send(Message::Text(message.to_string().into()))
            .await;
        sent.map_err(|_| Disconnected)
    }
}
