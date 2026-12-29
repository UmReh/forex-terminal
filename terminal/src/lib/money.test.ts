import { describe, expect, it } from "vitest";
import { marginFor, pnl, spreadPoints } from "./money";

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
