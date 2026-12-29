import { describe, expect, it } from "vitest";
import {
  averageEntry,
  formatMoney,
  marginFor,
  pnl,
  spreadPoints,
  volumeError,
} from "./money";
import type { Position } from "../api/types";

const eurusd = { base_currency: "EUR", quote_currency: "USD", contract_size: "100000" };
const gbpusd = { base_currency: "GBP", quote_currency: "USD", contract_size: "100000" };
const usdjpy = { base_currency: "USD", quote_currency: "JPY", contract_size: "100000" };

describe("pnl", () => {
  it("EURUSD: 0.00148 x 10,000 EUR = 14.80 USD", () => {
    expect(pnl(eurusd, "buy", "0.10", "1.08452", "1.08600")).toBe("14.80");
    expect(pnl(eurusd, "sell", "0.10", "1.08452", "1.08600")).toBe("-14.80");
  });

  it("GBPUSD: -0.00100 x 50,000 GBP = -50.00 USD", () => {
    expect(pnl(gbpusd, "buy", "0.50", "1.26510", "1.26410")).toBe("-50.00");
    expect(pnl(gbpusd, "sell", "0.50", "1.26510", "1.26410")).toBe("50.00");
  });

  it("USDJPY: 0.180 x 10,000 USD = 1,800 JPY, / 150 = 12.00 USD", () => {
    expect(pnl(usdjpy, "buy", "0.10", "149.820", "150.000")).toBe("12.00");
    expect(pnl(usdjpy, "sell", "0.10", "149.820", "150.000")).toBe("-12.00");
  });

  it("rounds to cents: 100 JPY / 150 = 0.666...", () => {
    expect(pnl(usdjpy, "buy", "0.01", "149.900", "150.000")).toBe("0.67");
    expect(pnl(usdjpy, "sell", "0.01", "149.900", "150.000")).toBe("-0.67");
  });

  it("never shows -0.00", () => {
    expect(pnl(eurusd, "sell", "0.10", "1.08452", "1.08452")).toBe("0.00");
    expect(pnl(usdjpy, "sell", "0.001", "149.999", "150.000")).toBe("0.00");
  });

  it("refuses pairs without USD", () => {
    const eurgbp = { base_currency: "EUR", quote_currency: "GBP", contract_size: "100000" };
    expect(() => pnl(eurgbp, "buy", "0.10", "0.85", "0.86")).toThrow();
  });
});

describe("marginFor", () => {
  it("values the base currency in USD, then divides by leverage", () => {
    expect(marginFor(eurusd, "0.10", "1.08452", 100)).toBe("108.45");
    expect(marginFor(gbpusd, "0.50", "1.26510", 100)).toBe("632.55");
  });

  it("USDJPY volume is already in USD, so price does not matter", () => {
    expect(marginFor(usdjpy, "0.10", "149.820", 100)).toBe("100.00");
  });

  it("rounds half a cent up: 1,084.50 / 100 = 10.845", () => {
    expect(marginFor(eurusd, "0.01", "1.08450", 100)).toBe("10.85");
  });
});

describe("spreadPoints", () => {
  it("counts in the last decimal place", () => {
    expect(spreadPoints("1.08440", "1.08452", 5)).toBe(12);
    expect(spreadPoints("149.820", "149.834", 3)).toBe(14);
  });
});

describe("formatMoney", () => {
  it.each([
    ["10000.00", "10,000.00"],
    ["1084670", "1,084,670.00"],
    ["999.99", "999.99"],
    ["0", "0.00"],
    ["-123456.7", "-123,456.70"],
    ["-1234.5", "-1,234.50"],
    ["-0.001", "0.00"],
  ])("shows %s as %s", (amount, shown) => {
    expect(formatMoney(amount)).toBe(shown);
  });
});

describe("volumeError", () => {
  const instrument = {
    ...eurusd, symbol: "EURUSD", digits: 5,
    min_volume: "0.01", max_volume: "50.00", volume_step: "0.01",
  };

  it.each(["0.01", "0.10", "1", "50", "50.00"])("accepts %s", (volume) => {
    expect(volumeError(volume, instrument)).toBe("");
  });

  it.each(["", "0", "0.001", "0.015", "50.01", "-1", "1e1", "abc"])("refuses %j", (volume) => {
    expect(volumeError(volume, instrument)).toBe("Enter 0.01 to 50.00 lots, in steps of 0.01");
  });
});

describe("averageEntry", () => {
  const position = (volume: string, open_price: string): Position => ({
    position_id: open_price, symbol: "EURUSD", side: "buy", volume, open_price,
    current_price: open_price, unrealized_pnl: "0.00", status: "open", opened_at: "",
  });

  it("weights by volume: (1 x 1.10 + 3 x 1.20) / 4 = 1.175", () => {
    const positions = [position("1.00", "1.10000"), position("3.00", "1.20000")];
    expect(averageEntry(positions, 5)).toEqual({ volume: "4.00", price: "1.17500" });
  });

  it("keeps the pair's precision", () => {
    const positions = [position("0.10", "149.820"), position("0.20", "149.830")];
    expect(averageEntry(positions, 3)).toEqual({ volume: "0.30", price: "149.827" });
  });
});
