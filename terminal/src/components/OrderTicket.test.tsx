// @vitest-environment jsdom
import { act } from "react";
import { createRoot } from "react-dom/client";
import type { Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { api } from "../api/api";
import { useStore } from "../lib/store";
import { OrderTicket } from "./OrderTicket";

vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);

let page: HTMLElement;
let root: Root;

const sendButton = () => page.querySelector<HTMLButtonElement>(".send")!;
const wait = (ms: number) => act(async () => vi.advanceTimersByTime(ms));

// Does what a browser does: Enter in a field clicks the form's send button, unless it is
// disabled or the page cancelled the key
async function pressEnter(repeat = false) {
  await act(async () => {
    const event = new KeyboardEvent("keydown", { key: "Enter", repeat, bubbles: true, cancelable: true });
    const allowed = page.querySelector("input")!.dispatchEvent(event);
    if (allowed) sendButton().click();
  });
}

async function pressEscape() {
  const event = new KeyboardEvent("keydown", { key: "Escape", bubbles: true });
  await act(async () => page.querySelector("input")!.dispatchEvent(event));
}

beforeEach(async () => {
  vi.useFakeTimers();
  await useStore.getState().login("demo@example.com", "demo-password");
  page = document.body.appendChild(document.createElement("div"));
  root = createRoot(page);
  await act(async () => root.render(<OrderTicket />));
  await wait(1);
});

afterEach(async () => {
  await act(async () => root.unmount());
  useStore.getState().logout();
  vi.useRealTimers();
  vi.restoreAllMocks();
});

it("sends one order when Enter is pressed repeatedly", async () => {
  const send = vi.spyOn(api, "placeOrder");
  for (let i = 0; i < 5; i++) await pressEnter();
  expect(send).toHaveBeenCalledTimes(1);
  expect(sendButton().disabled).toBe(true);

  await wait(300); // filled
  expect(page.textContent).toContain("filled at");
  await pressEnter();
  expect(send).toHaveBeenCalledTimes(2);
});

it("sends one order when Enter is held down, even after it fills", async () => {
  const send = vi.spyOn(api, "placeOrder");
  await pressEnter();
  for (let i = 0; i < 20; i++) {
    await wait(50);
    await pressEnter(true);
  }
  expect(send).toHaveBeenCalledTimes(1);
});

it("clears the ticket on Esc, but not while an order is in flight", async () => {
  page.querySelector<HTMLInputElement>("[name=stop_loss]")!.value = "1.07800";
  await pressEnter();
  await pressEscape();
  expect(sendButton().disabled).toBe(true);

  await wait(300);
  await pressEscape();
  expect(page.querySelector<HTMLInputElement>("[name=stop_loss]")!.value).toBe("");
  expect(page.textContent).not.toContain("filled at");
});
