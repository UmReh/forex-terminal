import { apiUrl, useMock } from "./api";
import { mock } from "./mock/orders";
import type { ClientMessage, ServerMessage } from "./types";

export type SocketStatus = "connecting" | "open" | "closed";

export interface SocketHandlers {
  onMessage(message: ServerMessage): void;
  onStatus(status: SocketStatus): void;
  onExpired(): void;
}

const TOKEN_REFUSED = 4401;
const FIRST_RETRY_MS = 1000;
const LONGEST_RETRY_MS = 30_000;

// Both return a function that closes the connection for good
export function connectServer(
  token: string,
  symbols: string[],
  handlers: SocketHandlers,
  lastSeq?: number,
) {
  let socket: WebSocket;
  let retryDelay = FIRST_RETRY_MS;
  let retryTimer: number | undefined;

  function open() {
    handlers.onStatus("connecting");
    socket = new WebSocket(`${apiUrl.replace(/^http/, "ws")}/api/v1/ws`);
    const send = (message: ClientMessage) => socket.send(JSON.stringify(message));

    socket.onopen = () => {
      send({ type: "auth", data: { access_token: token } });
      send({ type: "subscribe", data: { symbols, last_seq: lastSeq } });
    };
    socket.onmessage = (event) => {
      const message: ServerMessage = JSON.parse(event.data);
      lastSeq = message.seq;
      // The snapshot proves the server accepted our token
      if (message.type === "snapshot") {
        retryDelay = FIRST_RETRY_MS;
        handlers.onStatus("open");
      }
      handlers.onMessage(message);
    };
    socket.onclose = ({ code }) => {
      handlers.onStatus("closed");
      if (code === TOKEN_REFUSED) return handlers.onExpired();
      retryTimer = setTimeout(open, retryDelay);
      retryDelay = Math.min(retryDelay * 2, LONGEST_RETRY_MS);
    };
  }

  open();

  return () => {
    clearTimeout(retryTimer);
    // Late events from this socket must not touch a newer connection's status
    socket.onopen = socket.onmessage = socket.onclose = null;
    socket.close();
    handlers.onStatus("closed");
  };
}

export function connect(
  token: string,
  symbols: string[],
  handlers: SocketHandlers,
  lastSeq?: number,
) {
  if (useMock) return mock.connect(token, symbols, handlers);
  return connectServer(token, symbols, handlers, lastSeq);
}
