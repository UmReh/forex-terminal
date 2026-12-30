import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { connectServer } from "./socket";

class FakeSocket {
  static all: FakeSocket[] = [];
  sent: { type: string; data: Record<string, unknown> }[] = [];
  onopen: (() => void) | null = null;
  onmessage: ((event: { data: string }) => void) | null = null;
  onclose: ((event: { code: number }) => void) | null = null;

  constructor() {
    FakeSocket.all.push(this);
  }
  send(text: string) {
    this.sent.push(JSON.parse(text));
  }
  close() {}
  receive(type: string, seq: number) {
    this.onmessage?.({ data: JSON.stringify({ type, seq, ts: "", data: {} }) });
  }
}

const newest = () => FakeSocket.all[FakeSocket.all.length - 1];
const handlers = { onMessage: vi.fn(), onStatus: vi.fn(), onExpired: vi.fn() };
let disconnect: () => void;

beforeEach(() => {
  vi.useFakeTimers();
  vi.clearAllMocks();
  vi.stubGlobal("WebSocket", FakeSocket);
  FakeSocket.all = [];
  disconnect = connectServer("token-1", ["EURUSD"], handlers);
});

afterEach(() => {
  disconnect();
  vi.unstubAllGlobals();
  vi.useRealTimers();
});

it("authenticates before subscribing", () => {
  newest().onopen?.();
  expect(newest().sent.map((message) => message.type)).toEqual(["auth", "subscribe"]);
});

it("is open only once the snapshot arrives", () => {
  newest().onopen?.();
  expect(handlers.onStatus).toHaveBeenLastCalledWith("connecting");
  newest().receive("snapshot", 1);
  expect(handlers.onStatus).toHaveBeenLastCalledWith("open");
});

it("reconnects and sends the last seq it saw", () => {
  newest().onopen?.();
  newest().receive("snapshot", 7);
  newest().receive("quote", 9);
  newest().onclose?.({ code: 1006 });
  expect(handlers.onStatus).toHaveBeenLastCalledWith("closed");

  vi.advanceTimersByTime(1000);
  expect(FakeSocket.all).toHaveLength(2);
  newest().onopen?.();
  expect(newest().sent[1].data.last_seq).toBe(9);
});

it("can start from the last seq of an earlier connection", () => {
  disconnect();
  disconnect = connectServer("token-2", ["EURUSD"], handlers, 9);
  newest().onopen?.();
  expect(newest().sent[1].data.last_seq).toBe(9);
});

it("waits 1, 2, 4... up to 30 seconds, and starts over after a snapshot", () => {
  for (const seconds of [1, 2, 4, 8, 16, 30, 30]) {
    const before = FakeSocket.all.length;
    newest().onclose?.({ code: 1006 });
    vi.advanceTimersByTime(seconds * 1000 - 1);
    expect(FakeSocket.all).toHaveLength(before);
    vi.advanceTimersByTime(1);
    expect(FakeSocket.all).toHaveLength(before + 1);
  }
  newest().receive("snapshot", 1);
  newest().onclose?.({ code: 1006 });
  vi.advanceTimersByTime(1000);
  expect(FakeSocket.all).toHaveLength(9);
});

it("does not retry with a refused token", () => {
  newest().onclose?.({ code: 4401 });
  vi.advanceTimersByTime(60_000);
  expect(handlers.onExpired).toHaveBeenCalledOnce();
  expect(FakeSocket.all).toHaveLength(1);
});

it("ignores late events and stops retrying once we disconnect", () => {
  const old = newest();
  old.onclose?.({ code: 1006 });
  disconnect();
  handlers.onStatus.mockClear();
  old.onclose?.({ code: 1006 });
  vi.advanceTimersByTime(60_000);
  expect(handlers.onStatus).not.toHaveBeenCalled();
  expect(FakeSocket.all).toHaveLength(1);
});
