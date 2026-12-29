// Turns the raw quotes of liquidity providers into the prices our clients see.

use std::collections::HashMap;

use chrono::{DateTime, TimeDelta, Utc};
use rust_decimal::Decimal;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::{RwLock, broadcast};

use crate::domain::types::{Candle, Instrument, Quote, Symbol, now, start_of_minute};
use crate::lp::{LpEvent, LpQuote};

// One day, which is also what the daily high and low need
const CANDLES_KEPT: usize = 24 * 60;

pub struct Rules {
    pub markup_points: i64,
    pub max_age: TimeDelta,
    pub max_jump_percent: Decimal,
}

#[derive(Debug, PartialEq)]
pub enum Dropped {
    UnknownSymbol,
    Stale,
    Crossed,
    Outlier,
}

struct Market {
    digits: u32,
    lp_quotes: HashMap<String, LpQuote>,
    latest: Option<Quote>,
    candles: Vec<Candle>,
}

pub struct Prices {
    rules: Rules,
    markets: RwLock<HashMap<Symbol, Market>>,
    updates: broadcast::Sender<Quote>,
}

impl Prices {
    pub fn new(rules: Rules, instruments: &[Instrument]) -> Self {
        let market = |instrument: &Instrument| Market {
            digits: instrument.digits.unsigned_abs(),
            lp_quotes: HashMap::new(),
            latest: None,
            candles: Vec::new(),
        };
        let markets = instruments
            .iter()
            .map(|i| (i.symbol.clone(), market(i)))
            .collect();
        Self {
            rules,
            markets: RwLock::new(markets),
            updates: broadcast::channel(1024).0,
        }
    }

    pub fn updates(&self) -> broadcast::Receiver<Quote> {
        self.updates.subscribe()
    }

    pub fn markup(&self, digits: u32) -> Decimal {
        Decimal::new(self.rules.markup_points, digits)
    }

    // Takes candles of a provider's bid, so they get our markup too
    pub async fn add_history(&self, symbol: &str, mut candles: Vec<Candle>) {
        if let Some(market) = self.markets.write().await.get_mut(symbol) {
            let markup = self.markup(market.digits);
            for candle in &mut candles {
                candle.open -= markup;
                candle.high -= markup;
                candle.low -= markup;
                candle.close -= markup;
            }
            market.candles = candles;
        }
    }

    pub async fn latest(&self, symbol: &str) -> Option<Quote> {
        self.markets.read().await.get(symbol)?.latest.clone()
    }

    // For new orders: never trade on a price that may be gone
    pub async fn fresh(&self, symbol: &str) -> Option<Quote> {
        let quote = self.latest(symbol).await?;
        (now() - quote.ts <= self.rules.max_age).then_some(quote)
    }

    pub async fn all_known(&self) -> bool {
        let markets = self.markets.read().await;
        markets.values().all(|market| market.latest.is_some())
    }

    pub async fn candles(&self, symbol: &str, limit: usize) -> Option<Vec<Candle>> {
        let markets = self.markets.read().await;
        let candles = &markets.get(symbol)?.candles;
        Some(candles[candles.len().saturating_sub(limit)..].to_vec())
    }

    pub async fn follow(&self, mut events: broadcast::Receiver<LpEvent>) {
        loop {
            match events.recv().await {
                Ok(LpEvent::Quote(quote)) => {
                    let symbol = quote.symbol.clone();
                    if let Err(reason) = self.apply(quote, now()).await {
                        tracing::warn!(symbol, ?reason, "dropped a quote");
                    }
                }
                // Missing old quotes does no harm: a newer one follows
                Ok(_) | Err(RecvError::Lagged(_)) => {}
                Err(RecvError::Closed) => return,
            }
        }
    }

    pub async fn apply(&self, quote: LpQuote, now: DateTime<Utc>) -> Result<(), Dropped> {
        let mut markets = self.markets.write().await;
        let market = markets
            .get_mut(&quote.symbol)
            .ok_or(Dropped::UnknownSymbol)?;
        self.check(&quote, market.latest.as_ref(), now)?;

        let (symbol, ts) = (quote.symbol.clone(), quote.time);
        market.lp_quotes.insert(quote.lp_id.clone(), quote);
        let (best_bid, best_ask) = self.best(market, now).ok_or(Dropped::Crossed)?;

        let markup = self.markup(market.digits);
        let (bid, ask) = (best_bid - markup, best_ask + markup);
        add_tick(&mut market.candles, bid, ts);
        let (high, low) = day_range(&market.candles, bid, ts);
        let mut spread = ask - bid;
        spread.rescale(market.digits);

        let quote = Quote {
            symbol,
            bid,
            ask,
            // Without its decimal point, 0.00012 is 12 points
            spread_points: spread.mantissa() as i64,
            high,
            low,
            ts,
        };
        market.latest = Some(quote.clone());
        // Fails only when no client is connected
        _ = self.updates.send(quote);
        Ok(())
    }

    fn check(
        &self,
        quote: &LpQuote,
        latest: Option<&Quote>,
        now: DateTime<Utc>,
    ) -> Result<(), Dropped> {
        if now - quote.time > self.rules.max_age {
            return Err(Dropped::Stale);
        }
        if quote.bid <= Decimal::ZERO || quote.bid >= quote.ask {
            return Err(Dropped::Crossed);
        }
        // Compare only with a fresh price. After a real market gap, the old price expires and
        // the new level is accepted instead of being refused forever.
        if let Some(latest) = latest.filter(|latest| now - latest.ts <= self.rules.max_age) {
            let (old, new) = (latest.bid + latest.ask, quote.bid + quote.ask);
            let jump_percent = (new - old).abs() / old * Decimal::ONE_HUNDRED;
            if jump_percent > self.rules.max_jump_percent {
                return Err(Dropped::Outlier);
            }
        }
        Ok(())
    }

    // Highest bid and lowest ask among providers that are still quoting
    fn best(&self, market: &Market, now: DateTime<Utc>) -> Option<(Decimal, Decimal)> {
        let fresh = || {
            market
                .lp_quotes
                .values()
                .filter(|q| now - q.time <= self.rules.max_age)
        };
        let bid = fresh().map(|quote| quote.bid).max()?;
        let ask = fresh().map(|quote| quote.ask).min()?;
        (bid < ask).then_some((bid, ask))
    }
}

fn add_tick(candles: &mut Vec<Candle>, bid: Decimal, time: DateTime<Utc>) {
    let minute = start_of_minute(time);
    match candles.last_mut() {
        Some(last) if minute < last.time => {} // Late tick for a finished minute
        Some(last) if minute == last.time => {
            last.high = last.high.max(bid);
            last.low = last.low.min(bid);
            last.close = bid;
        }
        _ => candles.push(Candle {
            time: minute,
            open: bid,
            high: bid,
            low: bid,
            close: bid,
        }),
    }
    if candles.len() > CANDLES_KEPT {
        candles.remove(0);
    }
}

fn day_range(candles: &[Candle], bid: Decimal, time: DateTime<Utc>) -> (Decimal, Decimal) {
    let today = candles
        .iter()
        .filter(|candle| candle.time.date_naive() == time.date_naive());
    today.fold((bid, bid), |(high, low), candle| {
        (high.max(candle.high), low.min(candle.low))
    })
}

#[cfg(test)]
pub mod tests {
    use rust_decimal::dec;

    use super::*;

    pub fn test_prices() -> Prices {
        let instrument = |symbol: &str, base: &str, quote: &str, digits| Instrument {
            symbol: symbol.into(),
            base_currency: base.into(),
            quote_currency: quote.into(),
            digits,
            contract_size: dec!(100000),
            min_volume: dec!(0.01),
            max_volume: dec!(50.00),
            volume_step: dec!(0.01),
        };
        let rules = Rules {
            markup_points: 1,
            max_age: TimeDelta::seconds(2),
            max_jump_percent: dec!(0.5),
        };
        Prices::new(
            rules,
            &[
                instrument("EURUSD", "EUR", "USD", 5),
                instrument("USDJPY", "USD", "JPY", 3),
            ],
        )
    }

    pub fn eurusd(lp_id: &str, bid: Decimal, ask: Decimal, time: DateTime<Utc>) -> LpQuote {
        LpQuote {
            lp_id: lp_id.into(),
            symbol: "EURUSD".into(),
            bid,
            ask,
            time,
        }
    }

    fn at(time: &str) -> DateTime<Utc> {
        format!("2026-12-15T{time}Z").parse().unwrap()
    }

    #[tokio::test]
    async fn adds_the_markup_to_both_sides() {
        let (prices, t) = (test_prices(), at("09:30:00"));
        prices
            .apply(eurusd("a", dec!(1.08441), dec!(1.08451), t), t)
            .await
            .unwrap();
        let quote = prices.latest("EURUSD").await.unwrap();
        assert_eq!(
            (quote.bid, quote.ask, quote.spread_points),
            (dec!(1.08440), dec!(1.08452), 12)
        );
        assert_eq!(quote.bid.to_string(), "1.08440");
    }

    #[tokio::test]
    async fn takes_the_best_price_of_providers_that_still_quote() {
        let (prices, t) = (test_prices(), at("09:30:00"));
        prices
            .apply(eurusd("a", dec!(1.08441), dec!(1.08451), t), t)
            .await
            .unwrap();
        prices
            .apply(eurusd("b", dec!(1.08443), dec!(1.08455), t), t)
            .await
            .unwrap();
        let quote = prices.latest("EURUSD").await.unwrap();
        assert_eq!((quote.bid, quote.ask), (dec!(1.08442), dec!(1.08452)));

        // Provider b went quiet, so its bid no longer counts
        let later = at("09:30:03");
        prices
            .apply(eurusd("a", dec!(1.08441), dec!(1.08451), later), later)
            .await
            .unwrap();
        assert_eq!(prices.latest("EURUSD").await.unwrap().bid, dec!(1.08440));
    }

    #[tokio::test]
    async fn drops_stale_crossed_and_outlier_quotes() {
        let (prices, t) = (test_prices(), at("09:30:00"));
        prices
            .apply(eurusd("a", dec!(1.08441), dec!(1.08451), t), t)
            .await
            .unwrap();
        let before = prices.latest("EURUSD").await;

        let old = t - TimeDelta::milliseconds(2001);
        let cases = [
            (
                eurusd("a", dec!(1.08441), dec!(1.08451), old),
                Dropped::Stale,
            ),
            (
                eurusd("a", dec!(1.08451), dec!(1.08441), t),
                Dropped::Crossed,
            ),
            (
                eurusd("a", dec!(1.08441), dec!(1.08441), t),
                Dropped::Crossed,
            ),
            (eurusd("a", dec!(0), dec!(1.08441), t), Dropped::Crossed),
            (
                eurusd("a", dec!(1.09000), dec!(1.09010), t),
                Dropped::Outlier,
            ), // +0.52%
            (
                eurusd("a", dec!(1.07890), dec!(1.07900), t),
                Dropped::Outlier,
            ), // -0.51%
        ];
        for (quote, reason) in cases {
            assert_eq!(prices.apply(quote, t).await, Err(reason));
        }
        assert_eq!(prices.latest("EURUSD").await, before);
        // 0.49% is allowed
        prices
            .apply(eurusd("a", dec!(1.08972), dec!(1.08982), t), t)
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn accepts_a_new_level_once_the_old_price_is_stale() {
        let (prices, t) = (test_prices(), at("09:30:00"));
        prices
            .apply(eurusd("a", dec!(1.08441), dec!(1.08451), t), t)
            .await
            .unwrap();
        let later = at("09:30:03");
        prices
            .apply(eurusd("a", dec!(1.10000), dec!(1.10010), later), later)
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn builds_candles_and_the_range_of_the_utc_day() {
        let prices = test_prices();
        for (time, bid) in [
            ("23:58:10", dec!(1.08461)),
            ("23:59:10", dec!(1.08441)),
            ("23:59:50", dec!(1.08421)),
        ] {
            let time = at(time);
            prices
                .apply(eurusd("a", bid, bid + dec!(0.0001), time), time)
                .await
                .unwrap();
        }
        let quote = prices.latest("EURUSD").await.unwrap();
        assert_eq!((quote.high, quote.low), (dec!(1.08460), dec!(1.08420)));

        let candles = prices.candles("EURUSD", 1).await.unwrap();
        let candle = Candle {
            time: at("23:59:00"),
            open: dec!(1.08440),
            high: dec!(1.08440),
            low: dec!(1.08420),
            close: dec!(1.08420),
        };
        assert_eq!(candles, [candle]);

        let midnight = at("23:59:59") + TimeDelta::seconds(2);
        prices
            .apply(
                eurusd("a", dec!(1.08431), dec!(1.08441), midnight),
                midnight,
            )
            .await
            .unwrap();
        let quote = prices.latest("EURUSD").await.unwrap();
        assert_eq!((quote.high, quote.low), (dec!(1.08430), dec!(1.08430)));
    }
}
