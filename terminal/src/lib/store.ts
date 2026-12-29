import { create } from "zustand";
import { api } from "../api/api";
import { connect } from "../api/socket";
import type { SocketHandlers, SocketStatus } from "../api/socket";
import { RequestError } from "../api/types";
import type {
  Account,
  Candle,
  Instrument,
  OrderAccepted,
  OrderRequest,
  OrderUpdate,
  Position,
  Quote,
  ServerMessage,
  Tokens,
} from "../api/types";
import { addTick } from "./candles";
import { pnl } from "./money";

// Arrival time by our own clock, so a wrong clock on either side cannot make prices look stale
export type LiveQuote = Quote & { receivedAt: number };

interface State {
  token: string | null;
  status: SocketStatus;
  account: Account | null;
  instruments: Instrument[];
  quotes: Record<string, LiveQuote>;
  symbol: string;
  orders: Record<string, OrderUpdate>;
  positions: Position[];
  candles: Record<string, Candle[]>;
  historyFailed: boolean;
  notice: string;
}

interface Actions {
  login(email: string, password: string): Promise<void>;
  logout(): void;
  selectSymbol(symbol: string): void;
  placeOrder(order: OrderRequest): Promise<OrderAccepted>;
  closePosition(positionId: string): Promise<OrderAccepted>;
}

const loggedOut: State = {
  token: null,
  status: "closed",
  account: null,
  instruments: [],
  quotes: {},
  symbol: "",
  orders: {},
  positions: [],
  candles: {},
  historyFailed: false,
  notice: "",
};

const received = (quote: Quote): LiveQuote => ({ ...quote, receivedAt: Date.now() });

// Keeps P&L moving between server updates. The next position.updated replaces it.
function revalue(state: State, quotes: Record<string, LiveQuote>): Position[] {
  return state.positions.map((position) => {
    const quote = quotes[position.symbol];
    const instrument = state.instruments.find(({ symbol }) => symbol === position.symbol);
    if (!quote || !instrument) return position;
    const { side, volume, open_price } = position;
    const current_price = side === "buy" ? quote.bid : quote.ask;
    const unrealized_pnl = pnl(instrument, side, volume, open_price, current_price);
    return { ...position, current_price, unrealized_pnl };
  });
}

function updatePosition(positions: Position[], changed: Position): Position[] {
  const isChanged = ({ position_id }: Position) => position_id === changed.position_id;
  if (changed.status === "closed") return positions.filter((position) => !isChanged(position));
  if (!positions.some(isChanged)) return [...positions, changed];
  return positions.map((position) => (isChanged(position) ? changed : position));
}

// Prices show only the newest quote, but candles need every tick for their high and low
function applyQuotes(state: State, batch: LiveQuote[]): Partial<State> {
  const newest = Object.fromEntries(batch.map((quote) => [quote.symbol, quote]));
  const candles = { ...state.candles };
  for (const quote of batch) {
    candles[quote.symbol] = addTick(candles[quote.symbol] ?? [], quote);
  }
  return {
    quotes: { ...state.quotes, ...newest },
    positions: revalue(state, newest),
    candles,
  };
}

// Returns only the parts of the state that the message changes
function applyMessage(state: State, message: ServerMessage): Partial<State> {
  switch (message.type) {
    case "snapshot":
      return {
        account: message.data.account,
        quotes: Object.fromEntries(message.data.quotes.map((q) => [q.symbol, received(q)])),
        orders: Object.fromEntries(message.data.orders.map((o) => [o.order_id, o])),
        positions: message.data.positions,
      };
    case "order.updated":
      return { orders: { ...state.orders, [message.data.order_id]: message.data } };
    case "position.updated":
      return { positions: updatePosition(state.positions, message.data) };
    case "account.updated":
      return { account: message.data };
    default:
      return {};
  }
}

const SCREEN_UPDATE_MS = 250;
const RENEW_BEFORE_EXPIRY_MS = 60_000;
const RENEW_RETRY_MS = 5000;

let disconnect = () => {};
let openSocket = () => {};
let refreshToken: string | null = null;
let renewTimer: number | undefined;
let renewing: Promise<boolean> | null = null;
// Quotes that arrived since the last screen update
let waiting: LiveQuote[] = [];
// An order we sent without learning whether the server got it
let unconfirmed: { request: string; key: string } | null = null;

export const useStore = create<State & Actions>((set, get) => {
  function saveTokens(tokens: Tokens) {
    refreshToken = tokens.refresh_token;
    set({ token: tokens.access_token });
    clearTimeout(renewTimer);
    renewTimer = setTimeout(renewSoon, tokens.expires_in * 1000 - RENEW_BEFORE_EXPIRY_MS);
  }

  // Returns whether we have a new token
  async function requestTokens(oldToken: string): Promise<boolean> {
    try {
      const tokens = await api.refresh(oldToken);
      if (refreshToken !== oldToken) return false; // Logged out meanwhile
      saveTokens(tokens);
      openSocket(); // The old connection would end with the old token
      return true;
    } catch (cause) {
      if (refreshToken !== oldToken) return false;
      if (cause instanceof RequestError && cause.code === "UNAUTHORIZED") {
        get().logout();
        set({ notice: "Your session has ended. Log in again." });
      } else {
        clearTimeout(renewTimer);
        renewTimer = setTimeout(renewSoon, RENEW_RETRY_MS);
      }
      return false;
    }
  }

  // A refresh token works once, and using it twice ends the session. So everyone who needs a
  // new token at the same time waits for the same request.
  function renew(): Promise<boolean> {
    if (!refreshToken) return Promise.resolve(false);
    renewing ??= requestTokens(refreshToken).finally(() => (renewing = null));
    return renewing;
  }

  const renewSoon = () => void renew();

  // After a 401, gets a new token and tries once more
  async function withToken<T>(call: (token: string) => Promise<T>): Promise<T> {
    const token = get().token ?? "";
    try {
      return await call(token);
    } catch (cause) {
      const expired = cause instanceof RequestError && cause.code === "UNAUTHORIZED";
      if (!expired) throw cause;
      // Another request may have renewed it already
      const renewed = get().token !== token || (await renew());
      const newToken = get().token;
      if (!renewed || !newToken) throw cause;
      return call(newToken);
    }
  }

  return {
    ...loggedOut,

    async login(email, password) {
      const tokens = await api.login({ email, password });
      const instruments = await api.getInstruments(tokens.access_token);
      const symbols = instruments.map((instrument) => instrument.symbol);

      async function loadHistory() {
        try {
          const load = (s: string) => withToken((token) => api.getCandles(token, s));
          const history = await Promise.all(symbols.map(load));
          if (!get().token) return; // Logged out meanwhile
          const candles = Object.fromEntries(symbols.map((s, index) => [s, history[index]]));
          set({ candles, historyFailed: false });
        } catch {
          set({ historyFailed: true });
        }
      }

      const showQuotes = () => {
        if (waiting.length === 0) return;
        const batch = waiting;
        waiting = [];
        set((state) => applyQuotes(state, batch));
      };

      set({ instruments, symbol: symbols[0], notice: "" });
      saveTokens(tokens);
      const timer = setInterval(showQuotes, SCREEN_UPDATE_MS);
      const handlers: SocketHandlers = {
        onStatus: (status) => set({ status }),
        onMessage(message) {
          if (message.type === "quote") {
            waiting.push(received(message.data));
            return;
          }
          // Older quotes first, so they cannot overwrite the server's newer P&L
          showQuotes();
          set((state) => applyMessage(state, message));
          // Also after a reconnect, to fill in the candles we missed
          if (message.type === "snapshot") void loadHistory();
        },
        onExpired: renewSoon,
      };
      let closeSocket = connect(tokens.access_token, symbols, handlers);
      openSocket = () => {
        closeSocket();
        closeSocket = connect(get().token ?? "", symbols, handlers);
      };
      disconnect = () => {
        clearInterval(timer);
        closeSocket();
        waiting = [];
      };
    },

    logout() {
      disconnect();
      clearTimeout(renewTimer);
      refreshToken = null;
      renewing = null;
      unconfirmed = null;
      set(loggedOut);
    },

    selectSymbol: (symbol) => set({ symbol }),

    // Sending the same order again after a lost reply reuses its key, so it cannot fill twice
    async placeOrder(order) {
      const request = JSON.stringify(order);
      const key = unconfirmed?.request === request ? unconfirmed.key : crypto.randomUUID();
      unconfirmed = { request, key };
      try {
        const accepted = await withToken((token) => api.placeOrder(token, order, key));
        unconfirmed = null;
        return accepted;
      } catch (cause) {
        const refused = cause instanceof RequestError && cause.code !== "INTERNAL_ERROR";
        if (refused) unconfirmed = null;
        throw cause;
      }
    },

    closePosition(positionId) {
      const key = crypto.randomUUID();
      return withToken((token) => api.closePosition(token, positionId, key));
    },
  };
});
