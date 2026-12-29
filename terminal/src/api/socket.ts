import { apiUrl, useMock } from "./api";
import { mock } from "./mock/orders";
import type { ClientMessage, ServerMessage } from "./types";

export type SocketStatus = "connecting" | "open" | "closed";

export interface SocketHandlers {
  onMessage(message: ServerMessage): void;
  onStatus(status: SocketStatus): void;
}

// Both return a function that closes the connection
export function connectServer(token: string, symbols: string[], handlers: SocketHandlers) {
  const socket = new WebSocket(`${apiUrl.replace(/^http/, "ws")}/api/v1/ws`);
  const send = (message: ClientMessage) => socket.send(JSON.stringify(message));

  handlers.onStatus("connecting");
  socket.onopen = () => {
    send({ type: "auth", data: { access_token: token } });
    send({ type: "subscribe", data: { symbols } });
  };
  socket.onmessage = (event) => {
    const message: ServerMessage = JSON.parse(event.data);
    // The snapshot proves the server accepted our token
    if (message.type === "snapshot") handlers.onStatus("open");
    handlers.onMessage(message);
  };
  socket.onclose = () => handlers.onStatus("closed");

  return () => {
    // Late events from this socket must not touch a newer connection's status
    socket.onopen = socket.onmessage = socket.onclose = null;
    socket.close();
    handlers.onStatus("closed");
  };
}

export function connect(token: string, symbols: string[], handlers: SocketHandlers) {
  return useMock ? mock.connect(token, symbols, handlers) : connectServer(token, symbols, handlers);
}
