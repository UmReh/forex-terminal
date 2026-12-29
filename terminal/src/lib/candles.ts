import Decimal from "decimal.js";
import type { Quote } from "../api/types";

export interface Candle {
  time: number; // Start of the minute, in seconds since 1970 UTC
  open: string;
  high: string;
  low: string;
  close: string;
}

// Forex charts are drawn from the bid
export function addTick(candles: Candle[], { bid, ts }: Pick<Quote, "bid" | "ts">): Candle[] {
  const time = Math.floor(Date.parse(ts) / 60_000) * 60;
  const last = candles[candles.length - 1];

  if (!last || time > last.time) {
    return [...candles, { time, open: bid, high: bid, low: bid, close: bid }];
  }
  if (time < last.time) return candles; // Late tick for a finished minute

  const high = new Decimal(bid).greaterThan(last.high) ? bid : last.high;
  const low = new Decimal(bid).lessThan(last.low) ? bid : last.low;
  return [...candles.slice(0, -1), { ...last, high, low, close: bid }];
}
