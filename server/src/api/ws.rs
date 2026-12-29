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
use tokio::time::{MissedTickBehavior, interval, sleep, timeout};

use super::AppState;
use super::auth::Claims;
use crate::domain::types::{Quote, Symbol, now};
use crate::error::AppError;

const TOKEN_REFUSED: u16 = 4401;
const AUTH_TIMEOUT: Duration = Duration::from_secs(10);
const DEFAULT_RATE_MS: u64 = 250;
const FASTEST_RATE_MS: u64 = 100;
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

// The connection is gone, so there is nobody left to tell
struct Disconnected;

struct Client {
    socket: WebSocket,
    state: AppState,
    symbols: Vec<Symbol>,
    // The newest quote of each symbol that was not sent yet
    waiting: HashMap<Symbol, Quote>,
}

impl Client {
    fn new(socket: WebSocket, state: AppState) -> Self {
        Self {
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
        let mut quotes = self.state.prices.updates();
        let mut send_quotes = interval(Duration::from_millis(DEFAULT_RATE_MS));
        let seconds_left = claims.exp.saturating_sub(get_current_timestamp());
        let expired = sleep(Duration::from_secs(seconds_left));
        tokio::pin!(expired);

        loop {
            tokio::select! {
                message = self.socket.recv() => match message {
                    Some(Ok(Message::Text(text))) => match self.subscribe(&text).await {
                        Ok(rate) => {
                            send_quotes = interval(rate);
                            send_quotes.set_missed_tick_behavior(MissedTickBehavior::Delay);
                            self.send_snapshot().await?;
                        }
                        Err(error) => self.send("error", error.into_detail().1).await?,
                    },
                    Some(Ok(Message::Close(_)) | Err(_)) | None => return Err(Disconnected),
                    Some(Ok(_)) => {}
                },
                quote = quotes.recv() => match quote {
                    Ok(quote) if self.symbols.contains(&quote.symbol) => {
                        self.waiting.insert(quote.symbol.clone(), quote);
                    }
                    Ok(_) | Err(RecvError::Lagged(_)) => {}
                    Err(RecvError::Closed) => return Ok(()),
                },
                _ = send_quotes.tick() => {
                    for quote in std::mem::take(&mut self.waiting).into_values() {
                        self.send("quote", quote).await?;
                    }
                }
                () = &mut expired => {
                    self.close_refused().await;
                    return Ok(());
                }
            }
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
        self.send(
            "snapshot",
            json!({ "quotes": quotes, "orders": [], "positions": [] }),
        )
        .await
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
