import { create } from "zustand";
import { api } from "../api/api";
import { connect } from "../api/socket";
import type { SocketStatus } from "../api/socket";
import type { Account, ServerMessage } from "../api/types";

interface State {
  token: string | null;
  status: SocketStatus;
  account: Account | null;
}

interface Actions {
  login(email: string, password: string): Promise<void>;
  logout(): void;
}

const loggedOut: State = { token: null, status: "closed", account: null };

// Returns only the parts of the state that the message changes
function applyMessage(message: ServerMessage): Partial<State> {
  switch (message.type) {
    case "snapshot":
      return { account: message.data.account };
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

    set({ token: access_token });
    disconnect = connect(access_token, symbols, {
      onStatus: (status) => set({ status }),
      onMessage: (message) => set(applyMessage(message)),
    });
  },

  logout() {
    disconnect();
    set(loggedOut);
  },
}));
