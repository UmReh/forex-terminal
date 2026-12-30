// Talks to a real server over a real WebSocket.

use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use rust_decimal::{Decimal, dec};
use serde_json::{Value, json};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::{Instant, sleep, timeout};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async};
use uuid::Uuid;

use super::tests::{login, login_as, test_state};
use super::{AppState, router};
use crate::domain::types::now;
use crate::lp::LpEvent;
use crate::prices::tests::eurusd;

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

async fn start() -> (AppState, String, String) {
    let (state, _) = test_state().await;
    let (token, _) = login(&router(state.clone())).await;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://{}/api/v1/ws", listener.local_addr().unwrap());
    let app = router(state.clone());
    tokio::spawn(async move { axum::serve(listener, app).await });
    (state, url, token)
}

async fn send(socket: &mut Socket, message: Value) {
    socket
        .send(Message::text(message.to_string()))
        .await
        .unwrap();
}

async fn receive(socket: &mut Socket) -> Value {
    let message = timeout(Duration::from_secs(5), socket.next())
        .await
        .expect("no message");
    serde_json::from_str(message.unwrap().unwrap().to_text().unwrap()).unwrap()
}

async fn close_code(socket: &mut Socket) -> u16 {
    match timeout(Duration::from_secs(5), socket.next())
        .await
        .unwrap()
    {
        Some(Ok(Message::Close(Some(frame)))) => frame.code.into(),
        other => panic!("expected a close, got {other:?}"),
    }
}

async fn log_in(url: &str, token: &str) -> Socket {
    let (mut socket, _) = connect_async(url).await.unwrap();
    send(
        &mut socket,
        json!({ "type": "auth", "data": { "access_token": token } }),
    )
    .await;
    socket
}

async fn subscribe(socket: &mut Socket, data: Value) -> Value {
    send(socket, json!({ "type": "subscribe", "data": data })).await;
    receive(socket).await
}

async fn price(state: &AppState, bid: Decimal) {
    let quote = eurusd("a", bid, bid + dec!(0.0001), now());
    state.prices.apply(quote, now()).await.unwrap();
}

async fn buy(state: &AppState, token: &str) -> String {
    let user_id = state.jwt.verify(token).unwrap().sub;
    let request = json!({ "symbol": "EURUSD", "side": "buy", "type": "market", "volume": "0.10" });
    let request = serde_json::from_value(request).unwrap();
    let order = state
        .trading
        .place(user_id, Uuid::new_v4(), request)
        .await
        .unwrap();
    let id = order.order_id.to_string();
    let filled = LpEvent::Filled {
        id: id.clone(),
        volume: dec!(0.10),
        price: dec!(1.08451),
    };
    state.trading.apply(filled).await.unwrap();
    id
}

#[tokio::test]
async fn refuses_a_connection_without_a_valid_token() {
    let (_, url, _) = start().await;
    let mut socket = log_in(&url, "nonsense").await;
    assert_eq!(close_code(&mut socket).await, 4401);

    let (mut socket, _) = connect_async(&url).await.unwrap();
    send(
        &mut socket,
        json!({ "type": "subscribe", "data": { "symbols": ["EURUSD"] } }),
    )
    .await;
    assert_eq!(close_code(&mut socket).await, 4401);
}

#[tokio::test]
async fn sends_a_snapshot_then_quotes_with_a_rising_seq() {
    let (state, url, token) = start().await;
    price(&state, dec!(1.08441)).await;
    let mut socket = log_in(&url, &token).await;
    let snapshot = subscribe(&mut socket, json!({ "symbols": ["EURUSD"], "last_seq": 5 })).await;
    assert_eq!(snapshot["type"], "snapshot");
    assert_eq!(snapshot["data"]["quotes"][0]["bid"], "1.08440");

    price(&state, dec!(1.08443)).await;
    let quote = receive(&mut socket).await;
    assert_eq!(quote["type"], "quote");
    assert_eq!(quote["data"]["ask"], "1.08454");
    assert_eq!(quote["data"]["spread_points"], 12);
    assert!(quote["seq"].as_u64() > snapshot["seq"].as_u64());
    assert!(quote["ts"].as_str().unwrap().ends_with('Z'));
}

#[tokio::test]
async fn sends_only_the_newest_quote_at_the_chosen_rate() {
    let (state, url, token) = start().await;
    let mut socket = log_in(&url, &token).await;
    subscribe(
        &mut socket,
        json!({ "symbols": ["EURUSD"], "rate_ms": 400 }),
    )
    .await;
    sleep(Duration::from_millis(50)).await;

    let start = Instant::now();
    for points in 1..=20 {
        price(&state, dec!(1.08440) + Decimal::new(points, 5)).await;
    }
    assert_eq!(receive(&mut socket).await["data"]["bid"], "1.08459");
    assert!(start.elapsed() > Duration::from_millis(250));
}

#[tokio::test]
async fn explains_bad_messages_and_stays_connected() {
    let (_, url, token) = start().await;
    let mut socket = log_in(&url, &token).await;
    let error = subscribe(&mut socket, json!({ "symbols": ["XAUUSD"] })).await;
    assert_eq!(error["type"], "error");
    assert_eq!(error["data"]["code"], "INVALID_REQUEST");

    send(&mut socket, json!({ "type": "dance" })).await;
    assert_eq!(receive(&mut socket).await["type"], "error");
    let snapshot = subscribe(&mut socket, json!({ "symbols": ["USDJPY"] })).await;
    assert_eq!(snapshot["type"], "snapshot");
}

#[tokio::test]
async fn sends_orders_positions_and_the_account() {
    let (state, url, token) = start().await;
    price(&state, dec!(1.08441)).await;
    let mut socket = log_in(&url, &token).await;
    let snapshot = subscribe(&mut socket, json!({ "symbols": [] })).await;
    assert_eq!(snapshot["data"]["account"]["balance"], "10000.00");
    assert_eq!(snapshot["data"]["orders"], json!([]));

    let id = buy(&state, &token).await;
    let update = receive(&mut socket).await;
    assert_eq!(update["type"], "order.updated");
    let expected = json!({
        "order_id": id, "status": "filled", "filled_volume": "0.10", "avg_price": "1.08452"
    });
    assert_eq!(update["data"], expected);
    let position = receive(&mut socket).await;
    assert_eq!(position["type"], "position.updated");
    assert_eq!(position["data"]["unrealized_pnl"], "-1.20"); // The spread
    let account = receive(&mut socket).await;
    assert_eq!(account["type"], "account.updated");
    assert_eq!(account["data"]["equity"], "9998.80");

    // Then new values every second while a position is open
    price(&state, dec!(1.08601)).await;
    let position = receive(&mut socket).await;
    assert_eq!(position["data"]["unrealized_pnl"], "14.80");
    assert_eq!(receive(&mut socket).await["data"]["equity"], "10014.80");
}

#[tokio::test]
async fn updates_go_only_to_their_owner() {
    let (state, url, token) = start().await;
    price(&state, dec!(1.08441)).await;
    let (other_token, _) = login_as(&router(state.clone()), "demo2@example.com").await;
    let mut owner = log_in(&url, &token).await;
    let mut other = log_in(&url, &other_token).await;
    subscribe(&mut owner, json!({ "symbols": [] })).await;
    subscribe(&mut other, json!({ "symbols": [] })).await;

    buy(&state, &token).await;
    assert_eq!(receive(&mut owner).await["type"], "order.updated");
    let nothing = timeout(Duration::from_millis(300), other.next()).await;
    assert!(nothing.is_err(), "{nothing:?}");

    let snapshot = subscribe(&mut other, json!({ "symbols": [] })).await;
    assert_eq!(snapshot["data"]["orders"], json!([]));
    assert_eq!(snapshot["data"]["positions"], json!([]));
}
