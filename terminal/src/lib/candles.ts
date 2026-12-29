import Decimal from "decimal.js";
import type { Candle, Quote } from "../api/types";

export const MINUTE_MS = 60_000;

// Forex charts are drawn from the bid
export function addTick(candles: Candle[], { bid, ts }: Pick<Quote, "bid" | "ts">): Candle[] {
  const minute = Math.floor(Date.parse(ts) / MINUTE_MS) * MINUTE_MS;
  const last = candles[candles.length - 1];

  if (!last || minute > Date.parse(last.time)) {
    const time = new Date(minute).toISOString();
    return [...candles, { time, open: bid, high: bid, low: bid, close: bid }];
  }
  if (minute < Date.parse(last.time)) return candles; // Late tick for a finished minute

  const high = new Decimal(bid).greaterThan(last.high) ? bid : last.high;
  const low = new Decimal(bid).lessThan(last.low) ? bid : last.low;
  return [...candles.slice(0, -1), { ...last, high, low, close: bid }];
}
