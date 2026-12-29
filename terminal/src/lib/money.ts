import Decimal from "decimal.js";
import type { Instrument, Side } from "../api/types";

type Pair = Pick<Instrument, "base_currency" | "quote_currency" | "contract_size">;

// Rounding first avoids showing "-0.00" for tiny losses
export function formatMoney(amount: Decimal): string {
  return amount.toDecimalPlaces(2).toFixed(2);
}

// P&L is earned in the quote currency, then converted to USD
export function pnl(pair: Pair, side: Side, volume: string, open: string, close: string): string {
  const move = side === "buy" ? new Decimal(close).minus(open) : new Decimal(open).minus(close);
  const profit = move.times(volume).times(pair.contract_size);

  if (pair.quote_currency === "USD") return formatMoney(profit);
  if (pair.base_currency === "USD") return formatMoney(profit.dividedBy(close));
  throw new Error("Only pairs with USD are supported");
}

export function marginFor(pair: Pair, volume: string, price: string, leverage: number): string {
  const units = new Decimal(volume).times(pair.contract_size);

  if (pair.base_currency === "USD") return formatMoney(units.dividedBy(leverage));
  if (pair.quote_currency === "USD") return formatMoney(units.times(price).dividedBy(leverage));
  throw new Error("Only pairs with USD are supported");
}

export function spreadPoints(bid: string, ask: string, digits: number): number {
  return new Decimal(ask).minus(bid).times(new Decimal(10).pow(digits)).toNumber();
}
