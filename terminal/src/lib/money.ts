import Decimal from "decimal.js";
import type { Instrument, Position, Side } from "../api/types";

type Pair = Pick<Instrument, "base_currency" | "quote_currency" | "contract_size">;

// Plain decimal string, as the API sends it. Rounding first avoids "-0.00" for tiny losses.
export function toCents(amount: Decimal): string {
  return amount.toDecimalPlaces(2).toFixed(2);
}

// For the screen only: "10000" becomes "10,000.00"
export function formatMoney(amount: string): string {
  const [whole, cents] = toCents(new Decimal(amount)).split(".");
  return `${whole.replace(/\B(?=(\d{3})+$)/g, ",")}.${cents}`;
}

export function volumeError(volume: string, instrument: Instrument): string {
  const { min_volume, max_volume, volume_step } = instrument;
  const valid =
    /^\d+(\.\d+)?$/.test(volume) &&
    new Decimal(volume).greaterThanOrEqualTo(min_volume) &&
    new Decimal(volume).lessThanOrEqualTo(max_volume) &&
    new Decimal(volume).modulo(volume_step).isZero();
  return valid ? "" : `Enter ${min_volume} to ${max_volume} lots, in steps of ${volume_step}`;
}

// P&L is earned in the quote currency, then converted to USD
export function pnl(pair: Pair, side: Side, volume: string, open: string, close: string): string {
  const move = side === "buy" ? new Decimal(close).minus(open) : new Decimal(open).minus(close);
  const profit = move.times(volume).times(pair.contract_size);

  if (pair.quote_currency === "USD") return toCents(profit);
  if (pair.base_currency === "USD") return toCents(profit.dividedBy(close));
  throw new Error("Only pairs with USD are supported");
}

export function marginFor(pair: Pair, volume: string, price: string, leverage: number): string {
  const units = new Decimal(volume).times(pair.contract_size);

  if (pair.base_currency === "USD") return toCents(units.dividedBy(leverage));
  if (pair.quote_currency === "USD") return toCents(units.times(price).dividedBy(leverage));
  throw new Error("Only pairs with USD are supported");
}

// Volume-weighted, so a 1.00 lot position counts ten times as much as a 0.10 lot one
export function averageEntry(positions: Position[], digits: number) {
  const sum = (values: Decimal[]) => Decimal.sum(0, ...values);
  const volume = sum(positions.map((position) => new Decimal(position.volume)));
  const cost = sum(positions.map((position) => new Decimal(position.open_price).times(position.volume)));
  return { volume: volume.toFixed(2), price: cost.dividedBy(volume).toFixed(digits) };
}

export function spreadPoints(bid: string, ask: string, digits: number): number {
  return new Decimal(ask).minus(bid).times(new Decimal(10).pow(digits)).toNumber();
}
