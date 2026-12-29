import { create } from "zustand";
import { api } from "../api/api";
import { connect } from "../api/socket";
import type { SocketStatus } from "../api/socket";
import type { Account, Instrument, Quote, ServerMessage } from "../api/types";

// Arrival time by our own clock, so a wrong clock on either side cannot make prices look stale
export type LiveQuote = Quote & { receivedAt: number };

interface State {
  token: string | null;
  status: SocketStatus;
  account: Account | null;
  instruments: Instrument[];
  quotes: Record<string, LiveQuote>;
  symbol: string;
}

interface Actions {
  login(email: string, password: string): Promise<void>;
  logout(): void;
  selectSymbol(symbol: string): void;
}

const loggedOut: State = {
  token: null,
  status: "closed",
  account: null,
  instruments: [],
  quotes: {},
  symbol: "",
};

const received = (quote: Quote): LiveQuote => ({ ...quote, receivedAt: Date.now() });

// Returns only the parts of the state that the message changes
function applyMessage(state: State, message: ServerMessage): Partial<State> {
  switch (message.type) {
    case "snapshot":
      return {
        account: message.data.account,
        quotes: Object.fromEntries(message.data.quotes.map((q) => [q.symbol, received(q)])),
      };
    case "quote":
      return { quotes: { ...state.quotes, [message.data.symbol]: received(message.data) } };
    case "account.updated":
      return { account: message.data };
    default:
      return {};
  }
}

let disconnect = () => {};

export const useStore = create<State & Actions>((set) => ({
  ...loggedOut,

  async login(email, password) {
    const { access_token } = await api.login({ email, password });
    const instruments = await api.getInstruments(access_token);
    const symbols = instruments.map((instrument) => instrument.symbol);

    set({ token: access_token, instruments, symbol: symbols[0] });
    disconnect = connect(access_token, symbols, {
      onStatus: (status) => set({ status }),
      onMessage: (message) => set((state) => applyMessage(state, message)),
    });
  },

  logout() {
    disconnect();
    set(loggedOut);
  },

  selectSymbol: (symbol) => set({ symbol }),
}));
