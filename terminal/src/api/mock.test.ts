import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { MockServer } from "./mock/orders";
import type { OrderRequest, ServerMessage } from "./types";

const buy: OrderRequest = { symbol: "EURUSD", side: "buy", type: "market", volume: "0.10" };
let mock: MockServer;
let token: string;
let messages: ServerMessage[];
let disconnect: () => void;

function last<T extends ServerMessage["type"]>(type: T) {
  const found = messages.filter((message) => message.type === type).reverse()[0];
  return found as Extract<ServerMessage, { type: T }>;
}

beforeEach(async () => {
  vi.useFakeTimers();
  // 0.5 makes the random price move zero, so fills are predictable
  vi.spyOn(Math, "random").mockReturnValue(0.5);
  mock = new MockServer();
  messages = [];
  token = (await mock.login({ email: "demo@example.com", password: "demo-password" })).access_token;
  disconnect = mock.connect(token, ["EURUSD", "USDJPY"], {
    onMessage: (message) => messages.push(message),
    onStatus: () => {},
    onExpired: () => {},
  });
  vi.advanceTimersByTime(1);
});

afterEach(() => {
  disconnect();
  vi.useRealTimers();
  vi.restoreAllMocks();
});

it("rejects a wrong password", async () => {
  const wrong = mock.login({ email: "demo@example.com", password: "nope" });
  await expect(wrong).rejects.toMatchObject({ code: "INVALID_CREDENTIALS" });
});

it("starts with a snapshot, then quotes only the chosen symbols", () => {
  expect(messages[0].type).toBe("snapshot");
  expect(last("snapshot").data.account.balance).toBe("10000.00");
  vi.advanceTimersByTime(800);
  const symbols = messages.flatMap((m) => (m.type === "quote" ? [m.data.symbol] : []));
  expect(symbols).toEqual(["EURUSD", "USDJPY"]);
});

it("moves bid and ask together and tracks the high", () => {
  vi.mocked(Math.random).mockReturnValue(0.99); // +2 points
  vi.advanceTimersByTime(800);
  expect(messages.find((m) => m.type === "quote")!.data).toMatchObject({
    bid: "1.08442", ask: "1.08454", spread_points: 12, high: "1.08442", low: "1.08440",
  });
});

it("answers sent, then fills a buy at the ask", async () => {
  const accepted = await mock.placeOrder(token, buy, "key-1");
  expect(accepted.status).toBe("sent");
  expect(last("order.updated")).toBeUndefined();

  vi.advanceTimersByTime(300);
  expect(last("order.updated").data).toEqual({
    order_id: accepted.order_id, status: "filled", filled_volume: "0.10", avg_price: "1.08452",
  });
  // Bought at 1.08452, would sell at 1.08440: 12 points x 10,000 = -1.20
  expect(last("position.updated").data).toMatchObject({
    open_price: "1.08452", current_price: "1.08440", unrealized_pnl: "-1.20", status: "open",
  });
  expect(last("account.updated").data).toMatchObject({
    balance: "10000.00", equity: "9998.80", margin: "108.45", free_margin: "9890.35",
  });
});

it("fills a sell at the bid and values it at the ask", async () => {
  await mock.placeOrder(token, { ...buy, side: "sell" }, "key-1");
  vi.advanceTimersByTime(300);
  expect(last("position.updated").data).toMatchObject({
    open_price: "1.08440", current_price: "1.08452", unrealized_pnl: "-1.20",
  });
});

it("keeps opposite positions separate (hedging)", async () => {
  await mock.placeOrder(token, buy, "key-1");
  await mock.placeOrder(token, { ...buy, side: "sell" }, "key-2");
  vi.advanceTimersByTime(300);
  const ids = messages.flatMap((m) => (m.type === "position.updated" ? [m.data.position_id] : []));
  expect(new Set(ids).size).toBe(2);
});

it("moves P&L into the balance on close, once", async () => {
  await mock.placeOrder(token, buy, "key-1");
  vi.advanceTimersByTime(300);
  const id = last("position.updated").data.position_id;

  await mock.closePosition(token, id, "key-2");
  const again = mock.closePosition(token, id, "key-3");
  await expect(again).rejects.toMatchObject({ code: "POSITION_CLOSED" });

  vi.advanceTimersByTime(300);
  expect(last("position.updated").data).toMatchObject({ status: "closed", unrealized_pnl: "0.00" });
  expect(last("account.updated").data).toMatchObject({
    balance: "9998.80", equity: "9998.80", margin: "0.00", free_margin: "9998.80",
  });
});

it("does not place a second order for a repeated key", async () => {
  const first = await mock.placeOrder(token, buy, "key-1");
  expect(await mock.placeOrder(token, buy, "key-1")).toEqual(first);
  vi.advanceTimersByTime(300);
  expect(messages.filter((m) => m.type === "order.updated")).toHaveLength(1);

  const changed = mock.placeOrder(token, { ...buy, volume: "0.20" }, "key-1");
  await expect(changed).rejects.toMatchObject({ code: "IDEMPOTENCY_KEY_REUSED" });
});

it("refuses an order the account cannot cover", async () => {
  // 10 lots need 10,845.20 margin
  const order = mock.placeOrder(token, { ...buy, volume: "10.00" }, "key-1");
  await expect(order).rejects.toMatchObject({ code: "INSUFFICIENT_MARGIN" });
});

it("rejects the second of two orders that only fit one at a time", async () => {
  await mock.placeOrder(token, { ...buy, volume: "6.00" }, "key-1");
  await mock.placeOrder(token, { ...buy, volume: "6.00" }, "key-2");
  vi.advanceTimersByTime(300);
  expect(last("order.updated").data).toMatchObject({ status: "rejected", avg_price: null });
});

it.each(["0", "-1", "0.015", "51", "abc", ""])("refuses volume %j", async (volume) => {
  const order = mock.placeOrder(token, { ...buy, volume }, "key-1");
  await expect(order).rejects.toMatchObject({ code: "INVALID_REQUEST" });
});

it("has 120 one-minute candles that join up and end at the current price", async () => {
  vi.mocked(Math.random).mockRestore();
  await mock.login({ email: "demo@example.com", password: "demo-password" });
  const candles = await mock.getCandles(token, "USDJPY");
  expect(candles).toHaveLength(120);
  expect(candles[119].close).toBe("149.820");

  for (const [index, { time, open, high, low, close }] of candles.entries()) {
    expect(Number(high)).toBeGreaterThanOrEqual(Math.max(Number(open), Number(close)));
    expect(Number(low)).toBeLessThanOrEqual(Math.min(Number(open), Number(close)));
    expect(open).toMatch(/^\d+\.\d{3}$/);
    if (index === 0) continue;
    expect(open).toBe(candles[index - 1].close);
    expect(Date.parse(time) - Date.parse(candles[index - 1].time)).toBe(60_000);
  }
});

it("ticks each symbol at its own pace, 400 to 1200 ms apart, by at most 2 points", () => {
  vi.mocked(Math.random).mockRestore();
  vi.advanceTimersByTime(60_000);
  const quotes = messages.flatMap((m) => (m.type === "quote" ? [m.data] : []));
  const times = (symbol: string) =>
    quotes.filter((quote) => quote.symbol === symbol).map((quote) => Date.parse(quote.ts));

  const gaps = times("EURUSD").slice(2).map((time, i) => time - times("EURUSD")[i + 1]);
  expect(Math.min(...gaps)).toBeGreaterThanOrEqual(400);
  expect(Math.max(...gaps)).toBeLessThanOrEqual(1200);
  expect(times("EURUSD")).not.toEqual(times("USDJPY"));

  const bids = quotes.filter((q) => q.symbol === "EURUSD").map((q) => Number(q.bid));
  const steps = bids.slice(1).map((bid, i) => Math.abs(Math.round((bid - bids[i]) * 100_000)));
  expect(Math.max(...steps)).toBeLessThanOrEqual(2);
});
