// The same rules as money.ts in the terminal, tested with the same numbers.

use rust_decimal::{Decimal, RoundingStrategy};

use super::types::{Instrument, Side};

#[derive(Debug, PartialEq)]
pub struct UnsupportedPair;

pub fn to_cents(amount: Decimal) -> Decimal {
    let mut cents = amount.round_dp_with_strategy(2, RoundingStrategy::MidpointAwayFromZero);
    if cents.is_zero() {
        return Decimal::new(0, 2); // Avoids "-0.00"
    }
    cents.rescale(2);
    cents
}

// P&L is earned in the quote currency, then converted to USD
pub fn pnl(
    pair: &Instrument,
    side: Side,
    volume: Decimal,
    open: Decimal,
    close: Decimal,
) -> Result<Decimal, UnsupportedPair> {
    let price_move = match side {
        Side::Buy => close - open,
        Side::Sell => open - close,
    };
    let profit = price_move * volume * pair.contract_size;
    if pair.quote_currency == "USD" {
        Ok(to_cents(profit))
    } else if pair.base_currency == "USD" {
        Ok(to_cents(profit / close))
    } else {
        Err(UnsupportedPair)
    }
}

pub fn margin(
    pair: &Instrument,
    volume: Decimal,
    price: Decimal,
    leverage: i32,
) -> Result<Decimal, UnsupportedPair> {
    let units = volume * pair.contract_size;
    let leverage = Decimal::from(leverage);
    if pair.base_currency == "USD" {
        Ok(to_cents(units / leverage))
    } else if pair.quote_currency == "USD" {
        Ok(to_cents(units * price / leverage))
    } else {
        Err(UnsupportedPair)
    }
}

#[cfg(test)]
mod tests {
    use rust_decimal::dec;

    use super::*;

    fn pair(base: &str, quote: &str) -> Instrument {
        Instrument {
            symbol: format!("{base}{quote}"),
            base_currency: base.into(),
            quote_currency: quote.into(),
            digits: 5,
            contract_size: dec!(100000),
            min_volume: dec!(0.01),
            max_volume: dec!(50.00),
            volume_step: dec!(0.01),
        }
    }

    #[test]
    fn pnl_matches_the_terminal() {
        let (eurusd, gbpusd, usdjpy) = (pair("EUR", "USD"), pair("GBP", "USD"), pair("USD", "JPY"));
        // Pair, volume, open, close, P&L of a buy, P&L of a sell
        let cases = [
            (
                &eurusd,
                dec!(0.10),
                dec!(1.08452),
                dec!(1.08600),
                "14.80",
                "-14.80",
            ),
            (
                &gbpusd,
                dec!(0.50),
                dec!(1.26510),
                dec!(1.26410),
                "-50.00",
                "50.00",
            ),
            (
                &usdjpy,
                dec!(0.10),
                dec!(149.820),
                dec!(150.000),
                "12.00",
                "-12.00",
            ),
            (
                &usdjpy,
                dec!(0.01),
                dec!(149.900),
                dec!(150.000),
                "0.67",
                "-0.67",
            ),
            (
                &eurusd,
                dec!(0.10),
                dec!(1.08452),
                dec!(1.08452),
                "0.00",
                "0.00",
            ),
            (
                &usdjpy,
                dec!(0.001),
                dec!(149.999),
                dec!(150.000),
                "0.00",
                "0.00",
            ),
        ];
        for (pair, volume, open, close, buy, sell) in cases {
            let result = |side| pnl(pair, side, volume, open, close).unwrap().to_string();
            assert_eq!(
                (result(Side::Buy), result(Side::Sell)),
                (buy.into(), sell.into())
            );
        }
    }

    #[test]
    fn margin_matches_the_terminal() {
        let cases = [
            (pair("EUR", "USD"), dec!(0.10), dec!(1.08452), "108.45"),
            (pair("GBP", "USD"), dec!(0.50), dec!(1.26510), "632.55"),
            (pair("USD", "JPY"), dec!(0.10), dec!(149.820), "100.00"),
            (pair("EUR", "USD"), dec!(0.01), dec!(1.08450), "10.85"), // 10.845 rounds up
        ];
        for (pair, volume, price, expected) in cases {
            assert_eq!(
                margin(&pair, volume, price, 100).unwrap().to_string(),
                expected
            );
        }
    }

    #[test]
    fn refuses_pairs_without_usd() {
        let eurgbp = pair("EUR", "GBP");
        let result = pnl(&eurgbp, Side::Buy, dec!(0.10), dec!(0.85), dec!(0.86));
        assert_eq!(result, Err(UnsupportedPair));
        assert_eq!(
            margin(&eurgbp, dec!(0.10), dec!(0.85), 100),
            Err(UnsupportedPair)
        );
    }
}
