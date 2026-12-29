import Decimal from "decimal.js";
import { spreadPoints } from "../../lib/money";
import { RequestError } from "../types";
import type { Instrument, Quote } from "../types";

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

export function fail(code: string, message: string): never {
  throw new RequestError({ code, message, request_id: `req_${Date.now()}` });
}

export function findInstrument(symbol: string): Instrument {
  return (
    instruments.find((instrument) => instrument.symbol === symbol) ??
    fail("INVALID_REQUEST", `Unknown symbol ${symbol}`)
  );
}

export class PriceFeed {
  private quotes = new Map<string, Quote>();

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

  // One random step for every symbol
  move(): Quote[] {
    for (const quote of this.all()) this.quotes.set(quote.symbol, this.movePrice(quote));
    return this.all();
  }

  // shortcut: high and low cover the mock's lifetime, not the UTC day; the real server resets them
  private movePrice(quote: Quote): Quote {
    const { digits } = findInstrument(quote.symbol);
    const points = Math.floor(Math.random() * 7) - 3;
    const move = new Decimal(points).dividedBy(new Decimal(10).pow(digits));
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
