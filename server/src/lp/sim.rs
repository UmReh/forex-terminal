use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use rust_decimal::Decimal;
use tokio::sync::{Mutex, broadcast};
use tokio::time::sleep;

use super::{ClOrdId, LiquidityProvider, LpError, LpEvent, LpOrder, LpQuote};
use crate::domain::types::{Candle, Side, Symbol, now, start_of_minute};

const ID: &str = "simulator";
const TICKS_PER_MINUTE: usize = 75;

// Symbol, bid and ask in points, decimal places
const START_PRICES: [(&str, i64, i64, u32); 3] = [
    ("EURUSD", 108_441, 108_451, 5),
    ("GBPUSD", 126_511, 126_524, 5),
    ("USDJPY", 149_821, 149_833, 3),
];

#[derive(Clone, Copy)]
struct Price {
    bid: Decimal,
    ask: Decimal,
    digits: u32,
}

enum OrderState {
    Waiting,
    Filled {
        volume: Decimal,
        price: Decimal,
    },
    Rejected,
    #[allow(dead_code)] // Only cancel_order makes these
    Cancelled,
}

#[derive(Default)]
struct Market {
    connected: bool,
    prices: HashMap<Symbol, Price>,
    orders: HashMap<ClOrdId, OrderState>,
}

// Invents prices and fills every order. No real market is involved.
pub struct SimulatorLp {
    market: Arc<Mutex<Market>>,
    events: broadcast::Sender<LpEvent>,
    fill_delay: Duration,
}

impl SimulatorLp {
    pub fn new(fill_delay: Duration) -> Self {
        Self {
            market: Arc::default(),
            events: broadcast::channel(1024).0,
            fill_delay,
        }
    }
}

#[async_trait::async_trait]
impl LiquidityProvider for SimulatorLp {
    fn id(&self) -> &str {
        ID
    }

    async fn connect(&self) -> Result<(), LpError> {
        self.market.lock().await.connected = true;
        Ok(())
    }

    async fn subscribe(&self, symbols: &[Symbol]) -> Result<(), LpError> {
        let mut market = self.market.lock().await;
        if !market.connected {
            return Err(LpError::NotConnected);
        }
        for symbol in symbols {
            let start = START_PRICES.iter().find(|price| price.0 == symbol);
            let &(_, bid, ask, digits) = start.ok_or(LpError::UnknownSymbol)?;
            let price = Price {
                bid: Decimal::new(bid, digits),
                ask: Decimal::new(ask, digits),
                digits,
            };
            if market.prices.insert(symbol.clone(), price).is_none() {
                tokio::spawn(tick(
                    self.market.clone(),
                    self.events.clone(),
                    symbol.clone(),
                ));
            }
        }
        Ok(())
    }

    async fn send_order(&self, order: &LpOrder) -> Result<(), LpError> {
        let mut market = self.market.lock().await;
        if !market.connected {
            return Err(LpError::NotConnected);
        }
        if !market.prices.contains_key(&order.symbol) {
            return Err(LpError::UnknownSymbol);
        }
        if market.orders.contains_key(&order.id) {
            return Err(LpError::DuplicateOrder);
        }
        market.orders.insert(order.id.clone(), OrderState::Waiting);
        let filling = fill(self.market.clone(), self.events.clone(), order.clone());
        let delay = self.fill_delay;
        tokio::spawn(async move {
            sleep(delay).await;
            filling.await;
        });
        Ok(())
    }

    async fn cancel_order(&self, id: &ClOrdId) -> Result<(), LpError> {
        let mut market = self.market.lock().await;
        let state = market.orders.get_mut(id).ok_or(LpError::UnknownOrder)?;
        if let OrderState::Waiting = state {
            *state = OrderState::Cancelled;
        }
        // Too late to cancel is not an error: the event tells what really happened
        report(&self.events, id, state);
        Ok(())
    }

    async fn order_status(&self, id: &ClOrdId) -> Result<(), LpError> {
        let market = self.market.lock().await;
        let state = market.orders.get(id).ok_or(LpError::UnknownOrder)?;
        report(&self.events, id, state);
        Ok(())
    }

    fn events(&self) -> broadcast::Receiver<LpEvent> {
        self.events.subscribe()
    }
}

// Sending fails only when nobody is listening, which is fine
fn report(events: &broadcast::Sender<LpEvent>, id: &ClOrdId, state: &OrderState) {
    let id = id.clone();
    match state {
        OrderState::Waiting => {}
        OrderState::Filled { volume, price } => {
            let (volume, price) = (*volume, *price);
            _ = events.send(LpEvent::Filled { id, volume, price });
        }
        OrderState::Rejected => _ = events.send(LpEvent::Rejected { id }),
        OrderState::Cancelled => _ = events.send(LpEvent::Cancelled { id }),
    }
}

async fn tick(market: Arc<Mutex<Market>>, events: broadcast::Sender<LpEvent>, symbol: Symbol) {
    loop {
        sleep(Duration::from_millis(rand::random_range(400..=1200))).await;
        let mut market = market.lock().await;
        let Some(price) = market.prices.get_mut(&symbol) else {
            return;
        };
        let step = Decimal::new(random_step(), price.digits);
        price.bid += step;
        price.ask += step;
        _ = events.send(LpEvent::Quote(LpQuote {
            lp_id: ID.into(),
            symbol: symbol.clone(),
            bid: price.bid,
            ask: price.ask,
            time: now(),
        }));
    }
}

async fn fill(market: Arc<Mutex<Market>>, events: broadcast::Sender<LpEvent>, order: LpOrder) {
    let mut market = market.lock().await;
    let Some(price) = market.prices.get(&order.symbol).copied() else {
        return;
    };
    if let Some(state @ OrderState::Waiting) = market.orders.get_mut(&order.id) {
        // A buyer pays the ask, a seller gets the bid
        let (price, limit) = match order.side {
            Side::Buy => (price.ask, order.limit_price.unwrap_or(Decimal::MAX)),
            Side::Sell => (price.bid, order.limit_price.unwrap_or(Decimal::ZERO)),
        };
        let too_expensive = match order.side {
            Side::Buy => price > limit,
            Side::Sell => price < limit,
        };
        *state = if too_expensive {
            OrderState::Rejected
        } else {
            let volume = order.volume;
            OrderState::Filled { volume, price }
        };
        report(&events, &order.id, state);
    }
}

fn random_step() -> i64 {
    rand::random_range(-2..=2)
}

// Bid candles for the time before the server started. A random walk looks the same in both
// directions, so walk back from the start price.
pub fn history(symbol: &str, minutes: i64) -> Vec<Candle> {
    let Some(&(_, start, _, digits)) = START_PRICES.iter().find(|price| price.0 == symbol) else {
        return Vec::new();
    };
    let this_minute = start_of_minute(now());
    let mut points = start;
    let mut candles = Vec::new();
    for age in 0..minutes {
        let close = points;
        let (mut high, mut low) = (points, points);
        for _ in 0..TICKS_PER_MINUTE {
            points += random_step();
            high = high.max(points);
            low = low.min(points);
        }
        candles.push(Candle {
            time: this_minute - chrono::TimeDelta::minutes(age),
            open: Decimal::new(points, digits),
            high: Decimal::new(high, digits),
            low: Decimal::new(low, digits),
            close: Decimal::new(close, digits),
        });
    }
    candles.reverse();
    candles
}

#[cfg(test)]
mod tests {
    use rust_decimal::dec;

    use super::*;

    async fn connected() -> SimulatorLp {
        let lp = SimulatorLp::new(Duration::from_millis(300));
        lp.connect().await.unwrap();
        lp.subscribe(&["EURUSD".into()]).await.unwrap();
        lp
    }

    fn order(id: &str) -> LpOrder {
        LpOrder {
            id: id.into(),
            symbol: "EURUSD".into(),
            side: Side::Buy,
            volume: dec!(0.10),
            limit_price: None,
        }
    }

    async fn next_result(events: &mut broadcast::Receiver<LpEvent>) -> LpEvent {
        loop {
            match events.recv().await.unwrap() {
                LpEvent::Quote(_) => {}
                result => return result,
            }
        }
    }

    // Paused time jumps ahead whenever every task is waiting
    #[tokio::test(start_paused = true)]
    async fn ticks_every_400_to_1200_ms_by_at_most_2_points() {
        let lp = connected().await;
        let mut events = lp.events();
        let mut last = dec!(1.08441);
        for _ in 0..200 {
            let before = tokio::time::Instant::now();
            let LpEvent::Quote(quote) = events.recv().await.unwrap() else {
                panic!("expected a quote");
            };
            let gap = before.elapsed().as_millis();
            assert!((399..=1202).contains(&gap), "{gap} ms");
            assert!((quote.bid - last).abs() <= dec!(0.00002));
            assert_eq!(quote.ask - quote.bid, dec!(0.00010));
            last = quote.bid;
        }
    }

    #[tokio::test(start_paused = true)]
    async fn fills_once_and_repeats_the_same_answer_when_asked() {
        let lp = connected().await;
        let mut events = lp.events();
        lp.send_order(&order("a")).await.unwrap();
        assert_eq!(
            lp.send_order(&order("a")).await,
            Err(LpError::DuplicateOrder)
        );

        let filled = next_result(&mut events).await;
        assert_eq!(
            filled,
            LpEvent::Filled {
                id: "a".into(),
                volume: dec!(0.10),
                price: dec!(1.08451)
            }
        );
        lp.order_status(&"a".into()).await.unwrap();
        assert_eq!(next_result(&mut events).await, filled);
        assert_eq!(
            lp.order_status(&"b".into()).await,
            Err(LpError::UnknownOrder)
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_cancelled_order_does_not_fill() {
        let lp = connected().await;
        let mut events = lp.events();
        lp.send_order(&order("a")).await.unwrap();
        lp.cancel_order(&"a".into()).await.unwrap();
        sleep(Duration::from_secs(1)).await;
        assert_eq!(
            next_result(&mut events).await,
            LpEvent::Cancelled { id: "a".into() }
        );
        lp.order_status(&"a".into()).await.unwrap();
        assert_eq!(
            next_result(&mut events).await,
            LpEvent::Cancelled { id: "a".into() }
        );
    }

    #[tokio::test(start_paused = true)]
    async fn does_not_fill_beyond_the_limit_price() {
        let lp = connected().await;
        let mut events = lp.events();
        let cases = [
            ("a", Side::Buy, dec!(1.08451), true),
            ("b", Side::Buy, dec!(1.08450), false),
            ("c", Side::Sell, dec!(1.08441), true),
            ("d", Side::Sell, dec!(1.08442), false),
        ];
        for (id, side, limit, _) in cases {
            let limit_price = Some(limit);
            lp.send_order(&LpOrder {
                side,
                limit_price,
                ..order(id)
            })
            .await
            .unwrap();
        }
        // All fill after 300 ms, before the first price change at 400 ms
        for _ in cases {
            let (id, filled) = match next_result(&mut events).await {
                LpEvent::Filled { id, .. } => (id, true),
                LpEvent::Rejected { id } => (id, false),
                other => panic!("unexpected {other:?}"),
            };
            assert!(
                cases.iter().any(|case| case.0 == id && case.3 == filled),
                "{id}"
            );
        }
    }

    #[tokio::test]
    async fn needs_a_connection() {
        let lp = SimulatorLp::new(Duration::from_millis(300));
        assert_eq!(lp.send_order(&order("a")).await, Err(LpError::NotConnected));
        assert_eq!(
            lp.subscribe(&["EURUSD".into()]).await,
            Err(LpError::NotConnected)
        );
    }

    #[test]
    fn history_joins_up_and_ends_at_the_start_price() {
        let candles = history("USDJPY", 120);
        assert_eq!(candles.len(), 120);
        assert_eq!(candles[119].close, dec!(149.821));
        for pair in candles.windows(2) {
            assert_eq!(pair[0].close, pair[1].open);
            assert_eq!((pair[1].time - pair[0].time).num_seconds(), 60);
        }
    }
}
