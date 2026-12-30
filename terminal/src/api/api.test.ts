import { afterEach, expect, it, vi } from "vitest";
import { server } from "./api";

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

it("logs out although the reply has no body", async () => {
  const fetch = vi.fn(async (_url: string, _init: RequestInit) => new Response(null, { status: 204 }));
  vi.stubGlobal("fetch", fetch);
  await server.logout("token-1", "refresh-1");
  const [url, init] = fetch.mock.calls[0];
  expect(url).toMatch(/\/api\/v1\/auth\/logout$/);
  expect(init.headers).toMatchObject({ Authorization: "Bearer token-1" });
  expect(JSON.parse(init.body as string)).toEqual({ refresh_token: "refresh-1" });
});
