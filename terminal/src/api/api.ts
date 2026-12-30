import { mock } from "./mock/orders";
import { RequestError } from "./types";
import type {
  Candle,
  Instrument,
  LoginRequest,
  OrderAccepted,
  OrderRequest,
  Tokens,
} from "./types";

export const useMock = import.meta.env.VITE_USE_MOCK === "1";
export const apiUrl = import.meta.env.VITE_API_URL ?? "http://localhost:8080";

export interface Api {
  login(credentials: LoginRequest): Promise<Tokens>;
  refresh(refreshToken: string): Promise<Tokens>;
  logout(token: string, refreshToken: string): Promise<void>;
  getInstruments(token: string): Promise<Instrument[]>;
  getCandles(token: string, symbol: string): Promise<Candle[]>;
  placeOrder(token: string, order: OrderRequest, idempotencyKey: string): Promise<OrderAccepted>;
  closePosition(token: string, positionId: string, idempotencyKey: string): Promise<OrderAccepted>;
}

async function request(method: string, path: string, headers: HeadersInit, body?: unknown) {
  const response = await fetch(`${apiUrl}/api/v1${path}`, {
    method,
    headers: { "Content-Type": "application/json", ...headers },
    body: body === undefined ? undefined : JSON.stringify(body),
    signal: AbortSignal.timeout(10_000),
  });
  if (response.status === 204) return;
  const result = await response.json();
  if (!response.ok) throw new RequestError(result.error);
  return result;
}

const bearer = (token: string) => ({ Authorization: `Bearer ${token}` });

export const server: Api = {
  login: (credentials) => request("POST", "/auth/login", {}, credentials),

  refresh: (refreshToken) =>
    request("POST", "/auth/refresh", {}, { refresh_token: refreshToken }),

  logout: (token, refreshToken) =>
    request("POST", "/auth/logout", bearer(token), { refresh_token: refreshToken }),

  getInstruments: async (token) =>
    (await request("GET", "/instruments", bearer(token))).instruments,

  getCandles: async (token, symbol) => {
    const query = new URLSearchParams({ symbol, timeframe: "M1", limit: "120" });
    return (await request("GET", `/candles?${query}`, bearer(token))).candles;
  },

  placeOrder: (token, order, idempotencyKey) =>
    request("POST", "/orders", { ...bearer(token), "Idempotency-Key": idempotencyKey }, order),

  closePosition: (token, positionId, idempotencyKey) =>
    request("POST", `/positions/${encodeURIComponent(positionId)}/close`, {
      ...bearer(token),
      "Idempotency-Key": idempotencyKey,
    }),
};

export const api: Api = useMock ? mock : server;
