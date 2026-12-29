import { expect, it } from "vitest";
import { addTick } from "./candles";
import type { Candle } from "../api/types";

const tick = (time: string, bid: string) => ({ ts: `2026-12-15T${time}Z`, bid });
const build = (...ticks: ReturnType<typeof tick>[]) => ticks.reduce(addTick, [] as Candle[]);
const nineThirty = "2026-12-15T09:30:00.000Z";

it("builds one candle from the ticks of a minute", () => {
  const candles = build(
    tick("09:30:00.000", "1.08440"),
    tick("09:30:10.000", "1.08470"),
    tick("09:30:20.000", "1.08410"),
    tick("09:30:59.999", "1.08450"),
  );
  expect(candles).toEqual([
    { time: nineThirty, open: "1.08440", high: "1.08470", low: "1.08410", close: "1.08450" },
  ]);
});

it("starts a new candle on the next minute", () => {
  const candles = build(tick("09:30:59.999", "1.08440"), tick("09:31:00.000", "1.08450"));
  expect(candles.map((candle) => candle.time)).toEqual([nineThirty, "2026-12-15T09:31:00.000Z"]);
  expect(candles[1].open).toBe("1.08450");
});

it("ignores a late tick for a finished minute", () => {
  const candles = build(tick("09:31:00.000", "1.08450"));
  expect(addTick(candles, tick("09:30:59.000", "9.99999"))).toEqual(candles);
});

it("compares prices as numbers, not text", () => {
  const candles = build(tick("09:30:00.000", "99.990"), tick("09:30:01.000", "100.010"));
  expect(candles[0]).toMatchObject({ high: "100.010", low: "99.990" });
});
