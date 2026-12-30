import Decimal from "decimal.js";
import { marginFor, pnl, toCents, volumeError } from "../../lib/money";
import type { Api } from "../api";
import type { SocketHandlers } from "../socket";
import { fail, findInstrument, instruments, nextTickDelay, now, PriceFeed } from "./prices";
import type {
  Account,
  LoginRequest,
  Order,
  OrderAccepted,
  OrderRequest,
  Position,
  Quote,
  ServerMessage,
  Side,
} from "../types";

const TOKEN = "mock-access-token";
const LEVERAGE = 100;
const ACCOUNT_UPDATE_MS = 1000;
const FILL_DELAY_MS = 300;

const opposite = (side: Side): Side => (side === "buy" ? "sell" : "buy");
// A buy pays the ask, a sell gets the bid
const fillPrice = (side: Side, quote: Quote) => (side === "buy" ? quote.ask : quote.bid);

// Pretends to be the server, so the terminal can run without one.
export class MockServer implements Api {
  private balance = new Decimal("10000.00");
  private prices = new PriceFeed();
  private orders = new Map<string, Order>();
  private positions = new Map<string, Position>();
  private closing = new Set<string>();
  private responses = new Map<string, { request: string; response: OrderAccepted }>();
  private handlers: SocketHandlers | null = null;
  private symbols: string[] = [];
  private seq = 0;
  private lastId = 1000;

  // REST

  async login({ email, password }: LoginRequest) {
    if (email !== "demo@example.com" || password !== "demo-password")
      fail("INVALID_CREDENTIALS", "Wrong email or password");
    this.prices.buildHistory();
    return this.tokens();
  }

  async refresh() {
    return this.tokens();
  }

  async logout() {}

  async getInstruments(token: string) {
    this.checkToken(token);
    return instruments;
  }

  async getCandles(token: string, symbol: string) {
    this.checkToken(token);
    return this.prices.history(findInstrument(symbol).symbol);
  }

  async placeOrder(token: string, request: OrderRequest, idempotencyKey: string) {
    this.checkToken(token);
    return this.once(idempotencyKey, request, () => {
      const error = volumeError(request.volume, findInstrument(request.symbol));
      if (error) fail("INVALID_REQUEST", error);
      if (!this.canAfford(request)) fail("INSUFFICIENT_MARGIN", "Not enough free margin");

      const order = this.createOrder(request);
      setTimeout(() => this.fillOpening(order), FILL_DELAY_MS);
      return order;
    });
  }

  async closePosition(token: string, positionId: string, idempotencyKey: string) {
    this.checkToken(token);
    return this.once(idempotencyKey, { close: positionId }, () => {
      const position = this.positions.get(positionId) ?? fail("NOT_FOUND", "Position not found");
      if (this.closing.has(positionId)) fail("POSITION_CLOSED", "Position is already closed");
      this.closing.add(positionId);

      const { symbol, side, volume } = position;
      const order = this.createOrder({ symbol, side: opposite(side), type: "market", volume });
      setTimeout(() => this.fillClosing(order, positionId), FILL_DELAY_MS);
      return order;
    });
  }

  // WebSocket

  connect(token: string, symbols: string[], handlers: SocketHandlers) {
    const tickers = new Map<string, number>();
    let accountTimer: number | undefined;
    handlers.onStatus("connecting");

    // Each symbol ticks on its own, at random intervals
    const scheduleTick = (symbol: string) => {
      const timer = setTimeout(() => {
        this.tick(symbol);
        scheduleTick(symbol);
      }, nextTickDelay());
      tickers.set(symbol, timer);
    };

    const opening = setTimeout(() => {
      if (token !== TOKEN) return handlers.onExpired();
      this.handlers = handlers;
      this.symbols = symbols;
      handlers.onStatus("open");
      this.sendSnapshot();
      instruments.forEach(({ symbol }) => scheduleTick(symbol));
      accountTimer = setInterval(() => this.sendAccountUpdates(), ACCOUNT_UPDATE_MS);
    });

    return () => {
      clearTimeout(opening);
      clearInterval(accountTimer);
      tickers.forEach((timer) => clearTimeout(timer));
      if (this.handlers === handlers) this.handlers = null;
      handlers.onStatus("closed");
    };
  }

  private send(message: ServerMessage) {
    this.handlers?.onMessage(message);
  }

  private stamp() {
    this.seq += 1;
    return { seq: this.seq, ts: now() };
  }

  private sendSnapshot() {
    const data = {
      quotes: this.prices.all().filter((quote) => this.symbols.includes(quote.symbol)),
      orders: [...this.orders.values()].reverse().slice(0, 100),
      positions: this.openPositions(),
      account: this.account(),
    };
    this.send({ type: "snapshot", ...this.stamp(), data });
  }

  private sendOrder({ order_id, status, filled_volume, avg_price }: Order) {
    const data = { order_id, status, filled_volume, avg_price };
    this.send({ type: "order.updated", ...this.stamp(), data });
  }

  private sendPosition(position: Position) {
    this.send({ type: "position.updated", ...this.stamp(), data: position });
  }

  private sendAccount() {
    this.send({ type: "account.updated", ...this.stamp(), data: this.account() });
  }

  private tick(symbol: string) {
    const quote = this.prices.move(symbol);
    if (this.symbols.includes(symbol))
      this.send({ type: "quote", ...this.stamp(), data: quote });
    for (const position of this.openPositions())
      this.positions.set(position.position_id, this.revalue(position));
  }

  private sendAccountUpdates() {
    if (this.openPositions().length === 0) return;
    this.openPositions().forEach((position) => this.sendPosition(position));
    this.sendAccount();
  }

  // Orders

  // A repeated key returns the first response instead of placing a second order
  private once(key: string, request: unknown, createOrder: () => Order): OrderAccepted {
    const text = JSON.stringify(request);
    const earlier = this.responses.get(key);
    if (earlier && earlier.request !== text)
      fail("IDEMPOTENCY_KEY_REUSED", "Idempotency-Key was used for a different request");
    if (earlier) return earlier.response;

    const { order_id, status } = createOrder();
    const response = { order_id, status };
    this.responses.set(key, { request: text, response });
    return response;
  }

  private createOrder(request: OrderRequest): Order {
    const order: Order = {
      order_id: this.nextId("ord"),
      symbol: request.symbol,
      side: request.side,
      type: request.type,
      volume: request.volume,
      status: "sent",
      filled_volume: "0.00",
      avg_price: null,
      max_slippage_points: request.max_slippage_points ?? null,
      stop_loss: request.stop_loss ?? null,
      take_profit: request.take_profit ?? null,
      created_at: now(),
      updated_at: now(),
    };
    this.orders.set(order.order_id, order);
    return order;
  }

  private updateOrder(order: Order, changes: Partial<Order>) {
    const updated = { ...order, ...changes, updated_at: now() };
    this.orders.set(order.order_id, updated);
    this.sendOrder(updated);
  }

  private fillOpening(order: Order) {
    // Another order may have used the margin since this one was sent
    if (!this.canAfford(order)) return this.updateOrder(order, { status: "rejected" });

    const price = fillPrice(order.side, this.prices.quote(order.symbol));
    this.updateOrder(order, { status: "filled", filled_volume: order.volume, avg_price: price });

    const position = this.revalue({
      position_id: this.nextId("pos"),
      symbol: order.symbol,
      side: order.side,
      volume: order.volume,
      open_price: price,
      current_price: price,
      unrealized_pnl: "0.00",
      status: "open",
      opened_at: now(),
    });
    this.positions.set(position.position_id, position);
    this.sendPosition(position);
    this.sendAccount();
  }

  private fillClosing(order: Order, positionId: string) {
    const position = this.revalue(this.positions.get(positionId)!);
    const price = position.current_price;
    this.updateOrder(order, { status: "filled", filled_volume: order.volume, avg_price: price });

    this.balance = this.balance.plus(position.unrealized_pnl);
    const closed: Position = { ...position, unrealized_pnl: "0.00", status: "closed" };
    this.positions.set(positionId, closed);
    this.sendPosition(closed);
    this.sendAccount();
  }

  // Account

  private account(): Account {
    let equity = this.balance;
    let margin = new Decimal(0);
    for (const { symbol, volume, open_price, unrealized_pnl } of this.openPositions()) {
      equity = equity.plus(unrealized_pnl);
      margin = margin.plus(marginFor(findInstrument(symbol), volume, open_price, LEVERAGE));
    }
    return {
      account_id: "acc_1",
      currency: "USD",
      leverage: LEVERAGE,
      balance: toCents(this.balance),
      equity: toCents(equity),
      margin: toCents(margin),
      free_margin: toCents(equity.minus(margin)),
    };
  }

  private canAfford({ symbol, side, volume }: OrderRequest | Order): boolean {
    const price = fillPrice(side, this.prices.quote(symbol));
    const needed = marginFor(findInstrument(symbol), volume, price, LEVERAGE);
    return new Decimal(needed).lessThanOrEqualTo(this.account().free_margin);
  }

  // Closing a buy means selling, so its current price is the bid
  private revalue(position: Position): Position {
    const { symbol, side, volume, open_price } = position;
    const current_price = fillPrice(opposite(side), this.prices.quote(symbol));
    const unrealized_pnl = pnl(findInstrument(symbol), side, volume, open_price, current_price);
    return { ...position, current_price, unrealized_pnl };
  }

  private tokens() {
    return { access_token: TOKEN, refresh_token: "mock-refresh-token", expires_in: 900 };
  }

  private openPositions(): Position[] {
    return [...this.positions.values()].filter((position) => position.status === "open");
  }

  private nextId(prefix: string): string {
    this.lastId += 1;
    return `${prefix}_${this.lastId}`;
  }

  private checkToken(token: string) {
    if (token !== TOKEN) fail("UNAUTHORIZED", "Access token is invalid");
  }
}

export const mock = new MockServer();
