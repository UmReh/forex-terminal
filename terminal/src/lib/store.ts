import { create } from "zustand";
import { api } from "../api/api";
import { connect } from "../api/socket";
import type { SocketStatus } from "../api/socket";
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

let disconnect = () => {};
// Quotes that arrived since the last screen update
let waiting: LiveQuote[] = [];
// An order we sent without learning whether the server got it
let unconfirmed: { request: string; key: string } | null = null;

export const useStore = create<State & Actions>((set, get) => ({
  ...loggedOut,

  async login(email, password) {
    const { access_token } = await api.login({ email, password });
    const instruments = await api.getInstruments(access_token);
    const symbols = instruments.map((instrument) => instrument.symbol);


    async function loadHistory() {
      try {
        const history = await Promise.all(symbols.map((s) => api.getCandles(access_token, s)));
        if (get().token !== access_token) return; // Logged out meanwhile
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

    set({ token: access_token, instruments, symbol: symbols[0], notice: "" });
    const timer = setInterval(showQuotes, SCREEN_UPDATE_MS);
    const closeSocket = connect(access_token, symbols, {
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
      onExpired() {
        get().logout();
        set({ notice: "Your session has ended. Log in again." });
      },
    });
    disconnect = () => {
      clearInterval(timer);
      closeSocket();
      waiting = [];
    };
  },

  logout() {
    disconnect();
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
      const accepted = await api.placeOrder(get().token ?? "", order, key);
      unconfirmed = null;
      return accepted;
    } catch (cause) {
      const refused = cause instanceof RequestError && cause.code !== "INTERNAL_ERROR";
      if (refused) unconfirmed = null;
      throw cause;
    }
  },

  closePosition: (positionId) =>
    api.closePosition(get().token ?? "", positionId, crypto.randomUUID()),
}));
