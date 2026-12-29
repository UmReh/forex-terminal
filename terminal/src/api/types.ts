// Mirrors docs/openapi.json and docs/websocket.md.
// Prices, volumes and money are decimal strings. Times are UTC ISO 8601 strings.

export type Side = "buy" | "sell";
export type OrderType = "market";
export type OrderStatus =
  | "created"
  | "sent"
  | "accepted"
  | "partially_filled"
  | "filled"
  | "rejected"
  | "cancelled"
  | "unknown";

export interface LoginRequest {
  email: string;
  password: string;
}

export interface RefreshRequest {
  refresh_token: string;
}

export interface Tokens {
  access_token: string;
  refresh_token: string;
  expires_in: number;
}

export interface Account {
  account_id: string;
  currency: string;
  leverage: number;
  balance: string;
  equity: string;
  margin: string;
  free_margin: string;
}

export interface Instrument {
  symbol: string;
  base_currency: string;
  quote_currency: string;
  digits: number;
  contract_size: string;
  min_volume: string;
  max_volume: string;
  volume_step: string;
}

export interface OrderRequest {
  symbol: string;
  side: Side;
  type: OrderType;
  volume: string;
  max_slippage_points?: number;
  stop_loss?: string;
  take_profit?: string;
}

export interface OrderAccepted {
  order_id: string;
  status: OrderStatus;
}

export interface Order {
  order_id: string;
  symbol: string;
  side: Side;
  type: OrderType;
  volume: string;
  status: OrderStatus;
  filled_volume: string;
  avg_price: string | null;
  max_slippage_points: number | null;
  stop_loss: string | null;
  take_profit: string | null;
  created_at: string;
  updated_at: string;
}

export interface Position {
  position_id: string;
  symbol: string;
  side: Side;
  volume: string;
  open_price: string;
  current_price: string;
  unrealized_pnl: string;
  status: "open" | "closed";
  opened_at: string;
}

export interface ApiError {
  error: {
    code: string;
    message: string;
    request_id: string;
  };
}

export interface Quote {
  symbol: string;
  bid: string;
  ask: string;
  spread_points: number;
  high: string;
  low: string;
  ts: string;
}

export interface Candle {
  time: string;
  open: string;
  high: string;
  low: string;
  close: string;
}

export type OrderUpdate = Pick<
  Order,
  "order_id" | "status" | "filled_volume" | "avg_price"
>;

export interface Snapshot {
  quotes: Quote[];
  orders: Order[];
  positions: Position[];
  account: Account;
}

export type ClientMessage =
  | { type: "auth"; data: { access_token: string } }
  | {
      type: "subscribe";
      data: { symbols: string[]; rate_ms?: number; last_seq?: number };
    };

interface Envelope<Type extends string, Data> {
  type: Type;
  seq: number;
  ts: string;
  data: Data;
}

export type ServerMessage =
  | Envelope<"snapshot", Snapshot>
  | Envelope<"quote", Quote>
  | Envelope<"order.updated", OrderUpdate>
  | Envelope<"position.updated", Position>
  | Envelope<"account.updated", Account>
  | Envelope<"error", ApiError["error"]>;

export class RequestError extends Error {
  code: string;
  requestId: string;

  constructor(body: ApiError["error"]) {
    super(body.message);
    this.code = body.code;
    this.requestId = body.request_id;
  }
}
