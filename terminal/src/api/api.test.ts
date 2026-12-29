import { afterEach, expect, it, vi } from "vitest";
import { server } from "./api";
import { connectServer } from "./socket";

afterEach(() => vi.unstubAllGlobals());

function stubFetch(status: number, body: unknown) {
  const fetch = vi.fn(async (_url: string, _init: RequestInit) => Response.json(body, { status }));
  vi.stubGlobal("fetch", fetch);
  return fetch;
}

it("sends the token and Idempotency-Key with an order", async () => {
  const fetch = stubFetch(202, { order_id: "ord_1", status: "sent" });
  await server.placeOrder(
    "token-1",
    { symbol: "EURUSD", side: "buy", type: "market", volume: "0.10" },
    "key-1",
  );

  const [url, init] = fetch.mock.calls[0];
  expect(url).toMatch(/\/api\/v1\/orders$/);
  expect(init.headers).toMatchObject({ Authorization: "Bearer token-1", "Idempotency-Key": "key-1" });
  expect(JSON.parse(init.body as string).volume).toBe("0.10");
});

it("turns an error response into a RequestError", async () => {
  const error = { code: "INSUFFICIENT_MARGIN", message: "Not enough free margin", request_id: "req_77" };
  stubFetch(422, { error });
  const result = server.closePosition("token-1", "pos_1", "key-1");
  await expect(result).rejects.toMatchObject({ code: error.code, requestId: "req_77" });
});

it("authenticates before subscribing", () => {
  const sent: string[] = [];
  const socket = { send: (text: string) => sent.push(text), onopen: () => {} };
  vi.stubGlobal("WebSocket", vi.fn(function () { return socket; }));

  connectServer("token-1", ["EURUSD"], { onMessage: () => {}, onStatus: () => {} });
  socket.onopen();
  expect(sent.map((text) => JSON.parse(text).type)).toEqual(["auth", "subscribe"]);
});

it("ignores late events from a connection we closed", () => {
  const socket = { close: () => {}, onclose: null as (() => void) | null };
  vi.stubGlobal("WebSocket", vi.fn(function () { return socket; }));
  const onStatus = vi.fn();

  const disconnect = connectServer("token-1", ["EURUSD"], { onMessage: () => {}, onStatus });
  disconnect();
  expect(onStatus).toHaveBeenLastCalledWith("closed");
  onStatus.mockClear();
  socket.onclose?.();
  expect(onStatus).not.toHaveBeenCalled();
});
