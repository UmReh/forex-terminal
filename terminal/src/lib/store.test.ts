import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { api } from "../api/api";
import { RequestError } from "../api/types";
import type { OrderRequest } from "../api/types";
import { mock } from "../api/mock/orders";
import { useStore } from "./store";

const state = () => useStore.getState();
const buy: OrderRequest = { symbol: "EURUSD", side: "buy", type: "market", volume: "0.10" };

async function login() {
  await state().login("demo@example.com", "demo-password");
  vi.advanceTimersByTime(1);
}

beforeEach(() => {
  vi.useFakeTimers();
});

afterEach(() => {
  state().logout();
  vi.useRealTimers();
  vi.restoreAllMocks();
});

it("logs in, connects and loads the account", async () => {
  await state().login("demo@example.com", "demo-password");
  expect(state().status).toBe("connecting");
  vi.advanceTimersByTime(1);
  expect(state().status).toBe("open");
  expect(state().account?.balance).toBe("10000.00");
});

it("stays logged out after a wrong password", async () => {
  await expect(state().login("demo@example.com", "nope")).rejects.toThrow();
  expect(state().token).toBeNull();
});

it("keeps the newest quote per symbol with its arrival time", async () => {
  vi.spyOn(Math, "random").mockReturnValue(0.5); // a tick every 800 ms
  await state().login("demo@example.com", "demo-password");
  vi.advanceTimersByTime(1);
  expect(Object.keys(state().quotes)).toEqual(["EURUSD", "GBPUSD", "USDJPY"]);
  const first = state().quotes.EURUSD;

  // Arrives after 800 ms, shown at 1000 ms: the arrival time is the one that counts
  vi.advanceTimersByTime(1000);
  expect(state().quotes.EURUSD.receivedAt).toBe(first.receivedAt + 800);
});

it("clears everything on logout", async () => {
  await state().login("demo@example.com", "demo-password");
  vi.advanceTimersByTime(1);
  state().logout();
  expect(state()).toMatchObject({ token: null, status: "closed", account: null, quotes: {} });
});

it("opens a position, moves its P&L with each quote, and removes it on close", async () => {
  vi.spyOn(Math, "random").mockReturnValue(0.5); // price stands still
  await login();
  const { order_id } = await state().placeOrder(buy);
  vi.advanceTimersByTime(300);
  expect(state().orders[order_id].status).toBe("filled");

  const [position] = state().positions;
  vi.mocked(Math.random).mockReturnValue(0.99); // +2 points a tick
  vi.advanceTimersByTime(700);
  // 2 points x 10,000 EUR = 0.20 USD
  expect(Number(state().positions[0].unrealized_pnl) - Number(position.unrealized_pnl)).toBeCloseTo(0.2);

  await state().closePosition(position.position_id);
  vi.advanceTimersByTime(300);
  expect(state().positions).toEqual([]);
});

it("reuses the key when the reply was lost, and only then", async () => {
  await login();
  const send = vi.spyOn(api, "placeOrder");
  const keys = () => send.mock.calls.map((call) => call[2]);

  send.mockRejectedValueOnce(new TypeError("Failed to fetch"));
  await expect(state().placeOrder(buy)).rejects.toThrow();
  await state().placeOrder(buy); // retry of the lost order
  await state().placeOrder(buy); // a new order that happens to look the same
  expect(keys()[1]).toBe(keys()[0]);
  expect(keys()[2]).not.toBe(keys()[1]);
});

it("uses a new key after the server refused an order", async () => {
  await login();
  const send = vi.spyOn(api, "placeOrder");
  const refused = { code: "INSUFFICIENT_MARGIN", message: "", request_id: "" };
  send.mockRejectedValueOnce(new RequestError(refused));
  await expect(state().placeOrder(buy)).rejects.toThrow();
  await state().placeOrder(buy);
  expect(send.mock.calls[1][2]).not.toBe(send.mock.calls[0][2]);
});

it("shows a burst of quotes as one update, but keeps every tick in the candle", async () => {
  const connect = vi.spyOn(mock, "connect");
  await login();
  await vi.advanceTimersByTimeAsync(0); // history
  const { onMessage } = connect.mock.calls[0][2];
  const { quotes, candles } = state();
  const ts = new Date().toISOString();
  const send = (bid: string) =>
    onMessage({ type: "quote", seq: 1, ts, data: { ...quotes.EURUSD, bid, ts } });

  send("9.00000");
  send("0.50000");
  send("1.10000");
  expect(state().quotes).toBe(quotes);
  vi.advanceTimersByTime(249);
  expect(state().quotes.EURUSD.bid).toBe("1.10000");
  expect(state().candles.EURUSD.slice(-1)[0]).toMatchObject({ high: "9.00000", low: "0.50000" });
  expect(state().candles.EURUSD.length - candles.EURUSD.length).toBeLessThanOrEqual(1);
});

it("loads candle history again with every snapshot", async () => {
  const connect = vi.spyOn(mock, "connect");
  await login();
  await vi.advanceTimersByTimeAsync(0);
  expect(state().candles.EURUSD).toHaveLength(120);

  const load = vi.spyOn(api, "getCandles");
  const { quotes, positions, account } = state();
  const data = { quotes: Object.values(quotes), orders: [], positions, account: account! };
  connect.mock.calls[0][2].onMessage({ type: "snapshot", seq: 99, ts: "", data });
  expect(load).toHaveBeenCalledTimes(3);
});

it("keeps working when the history cannot be loaded", async () => {
  vi.spyOn(api, "getCandles").mockRejectedValue(new TypeError("Failed to fetch"));
  await login();
  await vi.advanceTimersByTimeAsync(2000);
  expect(state()).toMatchObject({ status: "open", historyFailed: true });
  expect(state().candles.EURUSD.length).toBeGreaterThan(0);
});

it("logs out with a reason when the token is no longer accepted", async () => {
  const connect = vi.spyOn(mock, "connect");
  await login();
  connect.mock.calls[0][2].onExpired();
  expect(state()).toMatchObject({ token: null, notice: "Your session has ended. Log in again." });
});
