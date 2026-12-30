// Orders through the real router and database, with a provider that answers when a test says so.

use std::sync::{Arc, Mutex};

use axum::Router;
use axum::http::StatusCode;
use rust_decimal::{Decimal, dec};
use serde_json::{Value, json};
use tokio::sync::broadcast;
use uuid::Uuid;

use super::tests::{get, login, login_as, post, send, test_state, with_token};
use super::{AppState, router};
use crate::domain::types::{Symbol, now};
use crate::lp::{ClOrdId, LiquidityProvider, LpError, LpEvent, LpOrder};
use crate::prices::tests::eurusd;

#[derive(Default)]
pub struct FakeLp {
    pub sent: Mutex<Vec<LpOrder>>,
    pub asked: Mutex<Vec<ClOrdId>>,
    pub lose_orders: Mutex<bool>,
}

#[async_trait::async_trait]
impl LiquidityProvider for FakeLp {
    fn id(&self) -> &str {
        "fake"
    }
    async fn connect(&self) -> Result<(), LpError> {
        Ok(())
    }
    async fn subscribe(&self, _: &[Symbol]) -> Result<(), LpError> {
        Ok(())
    }
    async fn send_order(&self, order: &LpOrder) -> Result<(), LpError> {
        if *self.lose_orders.lock().unwrap() {
            return Err(LpError::NotConnected);
        }
        self.sent.lock().unwrap().push(order.clone());
        Ok(())
    }
    async fn cancel_order(&self, _: &ClOrdId) -> Result<(), LpError> {
        Ok(())
    }
    async fn order_status(&self, id: &ClOrdId) -> Result<(), LpError> {
        self.asked.lock().unwrap().push(id.clone());
        let known = self
            .sent
            .lock()
            .unwrap()
            .iter()
            .any(|order| order.id == *id);
        if known {
            Ok(())
        } else {
            Err(LpError::UnknownOrder)
        }
    }
    fn events(&self) -> broadcast::Receiver<LpEvent> {
        broadcast::channel(1).1
    }
}

struct Desk {
    state: AppState,
    lp: Arc<FakeLp>,
    app: Router,
    token: String,
}

impl Desk {
    // EURUSD costs 1.08440 / 1.08452 after our markup
    async fn open() -> Self {
        let (state, lp) = test_state().await;
        let app = router(state.clone());
        let (token, _) = login(&app).await;
        let desk = Self {
            state,
            lp,
            app,
            token,
        };
        desk.price(dec!(1.08441)).await;
        desk
    }

    async fn second_user(&self) -> Self {
        let (token, _) = login_as(&self.app, "demo2@example.com").await;
        Self {
            state: self.state.clone(),
            lp: self.lp.clone(),
            app: self.app.clone(),
            token,
        }
    }

    async fn price(&self, bid: Decimal) {
        let quote = eurusd("fake", bid, bid + dec!(0.00010), now());
        self.state.prices.apply(quote, now()).await.unwrap();
    }

    async fn get(&self, path: &str) -> Value {
        let request = with_token(get(&format!("/api/v1{path}")), &self.token);
        let (status, _, body) = send(&self.app, request).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body
    }

    async fn post(&self, path: &str, key: &str, body: Value) -> (StatusCode, Value) {
        let mut request = with_token(post(&format!("/api/v1{path}"), body), &self.token);
        request
            .headers_mut()
            .insert("idempotency-key", key.parse().unwrap());
        let (status, _, body) = send(&self.app, request).await;
        (status, body)
    }

    async fn order(&self, body: Value) -> (StatusCode, Value) {
        self.post("/orders", &new_key(), body).await
    }

    async fn close(&self, position_id: &str) -> (StatusCode, Value) {
        self.post(
            &format!("/positions/{position_id}/close"),
            &new_key(),
            json!({}),
        )
        .await
    }

    // The provider fills the last order it received
    async fn fill(&self, price: Decimal) -> LpEvent {
        let order = self.lp.sent.lock().unwrap().last().unwrap().clone();
        let event = LpEvent::Filled {
            id: order.id,
            volume: order.volume,
            price,
        };
        self.state.trading.apply(event.clone()).await.unwrap();
        event
    }

    async fn make_overdue(&self) {
        sqlx::query("UPDATE orders SET created_at = now() - interval '6 seconds'")
            .execute(&self.state.db)
            .await
            .unwrap();
        self.state.trading.check_overdue().await.unwrap();
    }

    async fn last_status(&self) -> Value {
        self.get("/orders").await["orders"][0]["status"].clone()
    }

    async fn count(&self, query: &'static str) -> i64 {
        sqlx::query_scalar(query)
            .fetch_one(&self.state.db)
            .await
            .unwrap()
    }
}

fn new_key() -> String {
    Uuid::new_v4().to_string()
}

fn market(side: &str, volume: &str) -> Value {
    json!({ "symbol": "EURUSD", "side": side, "type": "market", "volume": volume })
}

#[tokio::test]
async fn a_filled_order_opens_a_position() {
    let desk = Desk::open().await;
    let (status, body) = desk.order(market("buy", "0.1")).await;
    assert_eq!(
        (status, &body["status"]),
        (StatusCode::ACCEPTED, &json!("sent"))
    );
    assert_eq!(desk.get("/positions").await["positions"], json!([]));

    desk.fill(dec!(1.08451)).await;
    let order = desk
        .get(&format!("/orders/{}", body["order_id"].as_str().unwrap()))
        .await;
    assert_eq!(order["status"], "filled");
    assert_eq!(order["volume"], "0.10");
    assert_eq!(order["filled_volume"], "0.10");
    assert_eq!(order["avg_price"], "1.08452"); // Provider's price plus our markup
    assert_eq!(order["stop_loss"], Value::Null);
    assert!(order.get("account_id").is_none());

    desk.price(dec!(1.08601)).await;
    let position = &desk.get("/positions").await["positions"][0];
    assert_eq!(position["open_price"], "1.08452");
    assert_eq!(position["current_price"], "1.08600");
    assert_eq!(position["unrealized_pnl"], "14.80");

    let account = desk.get("/account").await;
    let shown = ["balance", "equity", "margin", "free_margin"].map(|name| account[name].clone());
    assert_eq!(
        json!(shown),
        json!(["10000.00", "10014.80", "108.45", "9906.35"])
    );
}

#[tokio::test]
async fn a_repeated_key_places_one_order() {
    let desk = Desk::open().await;
    let key = new_key();
    let first = desk.post("/orders", &key, market("buy", "0.10")).await;
    desk.fill(dec!(1.08451)).await;
    assert_eq!(
        desk.post("/orders", &key, market("buy", "0.10")).await,
        first
    );
    assert_eq!(desk.lp.sent.lock().unwrap().len(), 1);

    let (status, body) = desk.post("/orders", &key, market("buy", "0.20")).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"]["code"], "IDEMPOTENCY_KEY_REUSED");

    // Two copies at the same moment
    let key = new_key();
    let copy = || desk.post("/orders", &key, market("sell", "0.10"));
    let (one, two) = tokio::join!(copy(), copy());
    assert_eq!(one, two);
    assert_eq!(desk.lp.sent.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn orders_on_their_way_already_use_margin() {
    let desk = Desk::open().await;
    // 9 lots need 9,760.68 of the 10,000.00
    assert_eq!(
        desk.order(market("buy", "9.00")).await.0,
        StatusCode::ACCEPTED
    );
    let (status, body) = desk.order(market("buy", "1.00")).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["error"]["code"], "INSUFFICIENT_MARGIN");

    // A rejected order gives its margin back
    let id = desk.lp.sent.lock().unwrap()[0].id.clone();
    desk.state
        .trading
        .apply(LpEvent::Rejected { id })
        .await
        .unwrap();
    assert_eq!(desk.last_status().await, "rejected");
    assert_eq!(
        desk.order(market("buy", "1.00")).await.0,
        StatusCode::ACCEPTED
    );
}

#[tokio::test]
async fn closing_moves_the_result_into_the_balance_once() {
    let desk = Desk::open().await;
    desk.order(market("buy", "0.10")).await;
    desk.fill(dec!(1.08451)).await;
    let position = desk.get("/positions").await["positions"][0].clone();
    let id = position["position_id"].as_str().unwrap();

    assert_eq!(desk.close(id).await.0, StatusCode::ACCEPTED);
    let (status, body) = desk.close(id).await; // While the first close is on its way
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"]["code"], "POSITION_CLOSED");

    desk.price(dec!(1.08601)).await;
    let filled = desk.fill(dec!(1.08601)).await;
    desk.state.trading.apply(filled).await.unwrap(); // The provider repeats itself
    assert_eq!(desk.close(id).await.0, StatusCode::CONFLICT);

    assert_eq!(desk.get("/positions").await["positions"], json!([]));
    let account = desk.get("/account").await;
    assert_eq!(account["balance"], "10014.80");
    assert_eq!(account["free_margin"], "10014.80");
    assert_eq!(desk.count("SELECT count(*) FROM executions").await, 2);
    assert_eq!(desk.count("SELECT count(*) FROM audit_log").await, 6);
}

#[tokio::test]
async fn a_rejected_close_can_be_tried_again() {
    let desk = Desk::open().await;
    desk.order(market("sell", "0.10")).await;
    desk.fill(dec!(1.08441)).await;
    let positions = desk.get("/positions").await;
    let id = positions["positions"][0]["position_id"].as_str().unwrap();

    desk.close(id).await;
    let order = desk.lp.sent.lock().unwrap()[1].id.clone();
    desk.state
        .trading
        .apply(LpEvent::Rejected { id: order })
        .await
        .unwrap();
    assert_eq!(desk.close(id).await.0, StatusCode::ACCEPTED);
}

#[tokio::test]
async fn an_overdue_order_is_asked_about_but_never_sent_again() {
    let desk = Desk::open().await;
    desk.order(market("buy", "0.10")).await;
    desk.state.trading.check_overdue().await.unwrap();
    assert_eq!(desk.last_status().await, "sent"); // Not overdue yet

    desk.make_overdue().await;
    desk.make_overdue().await;
    assert_eq!(desk.last_status().await, "unknown");
    assert_eq!(desk.lp.asked.lock().unwrap().len(), 2);
    assert_eq!(desk.lp.sent.lock().unwrap().len(), 1);

    desk.fill(dec!(1.08451)).await; // The late answer
    assert_eq!(desk.last_status().await, "filled");
    assert_eq!(
        desk.get("/positions").await["positions"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[tokio::test]
async fn an_order_the_provider_never_got_is_rejected() {
    let desk = Desk::open().await;
    *desk.lp.lose_orders.lock().unwrap() = true;
    assert_eq!(
        desk.order(market("buy", "0.10")).await.0,
        StatusCode::ACCEPTED
    );
    assert_eq!(desk.last_status().await, "rejected");
}

#[tokio::test]
async fn slippage_becomes_a_limit_in_the_providers_prices() {
    let desk = Desk::open().await;
    for side in ["buy", "sell"] {
        let mut order = market(side, "0.10");
        order["max_slippage_points"] = json!(10);
        assert_eq!(desk.order(order).await.0, StatusCode::ACCEPTED);
    }
    let limits: Vec<_> = desk
        .lp
        .sent
        .lock()
        .unwrap()
        .iter()
        .map(|o| o.limit_price)
        .collect();
    assert_eq!(limits, [Some(dec!(1.08461)), Some(dec!(1.08431))]);
}

#[tokio::test]
async fn refuses_bad_orders() {
    let desk = Desk::open().await;
    let with = |name: &str, value: Value| {
        let mut order = market("buy", "0.10");
        order[name] = value;
        order
    };
    for order in [
        with("symbol", json!("XAUUSD")),
        with("side", json!("hold")),
        with("type", json!("limit")),
        with("volume", json!(0.1)), // A number, not a string
        with("volume", json!("0.015")),
        with("volume", json!("0")),
        with("volume", json!("-1")),
        with("volume", json!("50.01")),
        with("max_slippage_points", json!(-1)),
        with("stop_loss", json!("0")),
    ] {
        let (status, body) = desk.order(order.clone()).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{order}");
        assert_eq!(body["error"]["code"], "INVALID_REQUEST");
    }
    let (status, _) = desk
        .post("/orders", "not-a-uuid", market("buy", "0.10"))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // USDJPY has no price yet
    let (status, body) = desk.order(with("symbol", json!("USDJPY"))).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["error"]["code"], "PRICE_UNAVAILABLE");
    assert!(desk.lp.sent.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_user_cannot_see_or_close_what_belongs_to_another() {
    let desk = Desk::open().await;
    let other = desk.second_user().await;
    let (_, body) = desk.order(market("buy", "0.10")).await;
    desk.fill(dec!(1.08451)).await;
    let order_path = format!("/orders/{}", body["order_id"].as_str().unwrap());
    let positions = desk.get("/positions").await;
    let position_id = positions["positions"][0]["position_id"].as_str().unwrap();

    assert_eq!(other.get("/orders").await["orders"], json!([]));
    assert_eq!(other.get("/positions").await["positions"], json!([]));
    assert_eq!(other.get("/account").await["equity"], "10000.00");
    let request = with_token(get(&format!("/api/v1{order_path}")), &other.token);
    assert_eq!(send(&other.app, request).await.0, StatusCode::NOT_FOUND);
    assert_eq!(other.close(position_id).await.0, StatusCode::NOT_FOUND);
    assert_eq!(other.close("not-a-uuid").await.0, StatusCode::NOT_FOUND);

    // The refused close sent nothing, and the owner can still close
    assert_eq!(desk.lp.sent.lock().unwrap().len(), 1);
    assert_eq!(desk.close(position_id).await.0, StatusCode::ACCEPTED);
}

#[tokio::test]
async fn the_ledger_cannot_be_rewritten() {
    let desk = Desk::open().await;
    for query in [
        "UPDATE ledger SET amount = 1",
        "DELETE FROM ledger",
        "DELETE FROM audit_log",
    ] {
        let error = sqlx::query(query)
            .execute(&desk.state.db)
            .await
            .unwrap_err();
        assert!(error.to_string().contains("permission denied"), "{error}");
    }
}

#[tokio::test]
async fn reset_clears_both_demo_accounts_and_nothing_else() {
    let desk = Desk::open().await;
    let second = desk.second_user().await;
    second.order(market("sell", "0.10")).await;
    second.fill(dec!(1.08441)).await;
    desk.order(market("buy", "0.10")).await;
    desk.fill(dec!(1.08451)).await;
    let positions = desk.get("/positions").await;
    desk.close(positions["positions"][0]["position_id"].as_str().unwrap())
        .await;
    desk.fill(dec!(1.08441)).await;
    assert_ne!(desk.get("/account").await["balance"], "10000.00");
    sqlx::raw_sql(
        "INSERT INTO users (email, password_hash) VALUES ('other@example.com', '');
         INSERT INTO accounts (user_id, currency, leverage)
         SELECT user_id, 'USD', 100 FROM users WHERE email = 'other@example.com';
         INSERT INTO ledger (account_id, amount, reason) SELECT account_id, 5, 'deposit'
         FROM accounts JOIN users USING (user_id) WHERE email = 'other@example.com'",
    )
    .execute(&desk.state.db)
    .await
    .unwrap();

    crate::db::reset_demo(&desk.state.db).await.unwrap();
    for user in [&desk, &second] {
        assert_eq!(user.get("/account").await["balance"], "10000.00");
        assert_eq!(user.get("/orders").await["orders"], json!([]));
        assert_eq!(user.get("/positions").await["positions"], json!([]));
    }
    assert_eq!(desk.count("SELECT count(*) FROM ledger").await, 3);
    // And the ledger is append-only again
    assert!(
        sqlx::query("DELETE FROM ledger")
            .execute(&desk.state.db)
            .await
            .is_err()
    );
}
