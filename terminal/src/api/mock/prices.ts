import Decimal from "decimal.js";
import { addTick, MINUTE_MS } from "../../lib/candles";
import { spreadPoints } from "../../lib/money";
import { RequestError } from "../types";
import type { Candle, Instrument, Quote } from "../types";

const MIN_TICK_MS = 400;
const MAX_TICK_MS = 1200;
const TICKS_PER_MINUTE = MINUTE_MS / ((MIN_TICK_MS + MAX_TICK_MS) / 2);
const HISTORY_MINUTES = 120;

const lots = {
  contract_size: "100000",
  min_volume: "0.01",
  max_volume: "50.00",
  volume_step: "0.01",
};
export const instruments: Instrument[] = [
  { symbol: "EURUSD", base_currency: "EUR", quote_currency: "USD", digits: 5, ...lots },
  { symbol: "GBPUSD", base_currency: "GBP", quote_currency: "USD", digits: 5, ...lots },
  { symbol: "USDJPY", base_currency: "USD", quote_currency: "JPY", digits: 3, ...lots },
];
const startPrices = [
  { symbol: "EURUSD", bid: "1.08440", ask: "1.08452" },
  { symbol: "GBPUSD", bid: "1.26510", ask: "1.26525" },
  { symbol: "USDJPY", bid: "149.820", ask: "149.834" },
];

export const now = () => new Date().toISOString();

// In points: -2 to +2
const randomStep = () => Math.floor(Math.random() * 5) - 2;

export const nextTickDelay = () =>
  MIN_TICK_MS + Math.floor(Math.random() * (MAX_TICK_MS - MIN_TICK_MS + 1));

export function fail(code: string, message: string): never {
  throw new RequestError({ code, message, request_id: `req_${Date.now()}` });
}

export function findInstrument(symbol: string): Instrument {
  return (
    instruments.find((instrument) => instrument.symbol === symbol) ??
    fail("INVALID_REQUEST", `Unknown symbol ${symbol}`)
  );
}

// A random walk looks the same in both directions, so walk back from the current price.
// Whole points keep the many small steps exact and fast.
function walkBack({ symbol, bid }: Quote): Candle[] {
  const { digits } = findInstrument(symbol);
  const point = new Decimal(10).pow(-digits);
  const price = (points: number) => point.times(points).plus(bid).toFixed(digits);
  const thisMinute = Math.floor(Date.now() / MINUTE_MS) * MINUTE_MS;
  const candles: Candle[] = [];
  let points = 0;

  for (let age = 0; age < HISTORY_MINUTES; age++) {
    const close = points;
    let high = points;
    let low = points;
    for (let tick = 0; tick < TICKS_PER_MINUTE; tick++) {
      points += randomStep();
      high = Math.max(high, points);
      low = Math.min(low, points);
    }
    candles.push({
      time: new Date(thisMinute - age * MINUTE_MS).toISOString(),
      open: price(points),
      high: price(high),
      low: price(low),
      close: price(close),
    });
  }
  return candles.reverse();
}

export class PriceFeed {
  private quotes = new Map<string, Quote>();
  private candles = new Map<string, Candle[]>();

  constructor() {
    for (const { symbol, bid, ask } of startPrices) {
      const spread_points = spreadPoints(bid, ask, findInstrument(symbol).digits);
      this.quotes.set(symbol, { symbol, bid, ask, spread_points, high: bid, low: bid, ts: now() });
    }
  }

  all(): Quote[] {
    return [...this.quotes.values()];
  }

  quote(symbol: string): Quote {
    return this.quotes.get(symbol)!;
  }

  history(symbol: string): Candle[] {
    return (this.candles.get(symbol) ?? []).slice(-HISTORY_MINUTES);
  }

  buildHistory() {
    for (const quote of this.all()) {
      const candles = walkBack(quote);
      const high = Decimal.max(quote.high, ...candles.map((candle) => candle.high));
      const low = Decimal.min(quote.low, ...candles.map((candle) => candle.low));
      const { digits } = findInstrument(quote.symbol);
      this.candles.set(quote.symbol, candles);
      this.quotes.set(quote.symbol, {
        ...quote,
        high: high.toFixed(digits),
        low: low.toFixed(digits),
      });
    }
  }

  // One random step
  move(symbol: string): Quote {
    const quote = this.movePrice(this.quote(symbol));
    this.quotes.set(symbol, quote);
    this.candles.set(symbol, addTick(this.candles.get(symbol) ?? [], quote));
    return quote;
  }

  // shortcut: high and low cover the mock's history and lifetime, not the UTC day; the real server resets them
  private movePrice(quote: Quote): Quote {
    const { digits } = findInstrument(quote.symbol);
    const move = new Decimal(randomStep()).dividedBy(new Decimal(10).pow(digits));
    const bid = new Decimal(quote.bid).plus(move);
    return {
      ...quote,
      bid: bid.toFixed(digits),
      ask: new Decimal(quote.ask).plus(move).toFixed(digits),
      high: Decimal.max(quote.high, bid).toFixed(digits),
      low: Decimal.min(quote.low, bid).toFixed(digits),
      ts: now(),
    };
  }
}
