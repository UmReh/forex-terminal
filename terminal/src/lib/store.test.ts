import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { useStore } from "./store";

const state = () => useStore.getState();

beforeEach(() => {
  vi.useFakeTimers();
});

afterEach(() => {
  state().logout();
  vi.useRealTimers();
});

it("logs in, connects and loads the account", async () => {
  await state().login("demo@example.com", "demo-password");
  expect(state().status).toBe("connecting");
  vi.advanceTimersByTime(1);
  expect(state().status).toBe("open");
  expect(state().account?.balance).toBe("10000.00");
});

it("stays logged out after a wrong password", async () => {
  await expect(state().login("demo@example.com", "nope")).rejects.toThrow();
  expect(state().token).toBeNull();
});

it("clears everything on logout", async () => {
  await state().login("demo@example.com", "demo-password");
  vi.advanceTimersByTime(1);
  state().logout();
  expect(state()).toMatchObject({ token: null, status: "closed", account: null });
});
