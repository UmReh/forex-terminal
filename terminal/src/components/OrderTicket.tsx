import { useState } from "react";
import type { FormEvent, KeyboardEvent } from "react";
import Decimal from "decimal.js";
import { RequestError } from "../api/types";
import type { OrderRequest, OrderUpdate, Side } from "../api/types";
import { formatMoney, marginFor, volumeError } from "../lib/money";
import { useStore } from "../lib/store";

const DEFAULT_VOLUME = "0.10";
const decimal = "\\d+(\\.\\d+)?";

// "unknown" counts as finished: the server has given up waiting
function isInFlight(order: OrderUpdate | undefined) {
  const finished = ["filled", "rejected", "cancelled", "unknown"];
  return !order || !finished.includes(order.status);
}

function resultText(order: OrderUpdate | undefined) {
  switch (order?.status) {
    case "filled":
      return `filled at ${order.avg_price}`;
    case "partially_filled":
      return `partly filled, ${order.filled_volume} so far`;
    case "rejected":
      return "rejected";
    case "cancelled":
      return "cancelled";
    case "unknown":
      return "not confirmed. It may have filled, so check your positions before sending again";
    default:
      return "sent, waiting for the fill";
  }
}

function readOrder(form: HTMLFormElement, symbol: string, side: Side): OrderRequest {
  const data = new FormData(form);
  const text = (name: string) => String(data.get(name)) || undefined;
  const slippage = text("slippage");
  return {
    symbol,
    side,
    type: "market",
    volume: String(data.get("volume")),
    max_slippage_points: slippage === undefined ? undefined : Number(slippage),
    stop_loss: text("stop_loss"),
    take_profit: text("take_profit"),
  };
}

export function OrderTicket() {
  const symbol = useStore((state) => state.symbol);
  const instrument = useStore((state) => state.instruments.find((i) => i.symbol === symbol));
  const quote = useStore((state) => state.quotes[symbol]);
  const account = useStore((state) => state.account);
  const connected = useStore((state) => state.status === "open");
  const orders = useStore((state) => state.orders);
  const placeOrder = useStore((state) => state.placeOrder);

  const [side, setSide] = useState<Side>("buy");
  const [volume, setVolume] = useState(DEFAULT_VOLUME);
  const [clears, setClears] = useState(0);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [sent, setSent] = useState<{ id: string; label: string } | null>(null);

  const waiting = busy || (sent !== null && isInFlight(orders[sent.id]));
  const label = `${side === "buy" ? "Buy" : "Sell"} ${volume} ${symbol}`;
  const invalid = instrument ? volumeError(volume, instrument) : "";
  const price = side === "buy" ? quote?.ask : quote?.bid;
  const margin =
    instrument && account && price && !invalid
      ? marginFor(instrument, volume, price, account.leverage)
      : null;
  const tooMuch = margin && account && new Decimal(margin).greaterThan(account.free_margin);

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (invalid || waiting) return;
    setBusy(true);
    setError("");
    setSent(null);
    try {
      const { order_id } = await placeOrder(readOrder(event.currentTarget, symbol, side));
      setSent({ id: order_id, label });
    } catch (cause) {
      const refused = cause instanceof RequestError;
      setError(refused ? cause.message : "No reply from the server. Send again to retry safely.");
    }
    setBusy(false);
  }

  function clear() {
    setVolume(DEFAULT_VOLUME);
    setClears(clears + 1);
    setError("");
    setSent(null);
  }

  function onKeyDown(event: KeyboardEvent) {
    // Not while an order is in flight: that would unlock the send button
    if (event.key === "Escape" && !waiting) clear();
    // Holding Enter must not send one order after another
    if (event.key === "Enter" && event.repeat) event.preventDefault();
  }

  return (
    <section className="order">
      <h2>New {symbol} order</h2>
      <form onSubmit={submit} onKeyDown={onKeyDown}>
        <div className="sides">
          {(["sell", "buy"] as const).map((option) => (
            <button
              key={option}
              type="button"
              className={option}
              aria-pressed={side === option}
              onClick={() => setSide(option)}
            >
              {option === "buy" ? `Buy ${quote?.ask ?? ""}` : `Sell ${quote?.bid ?? ""}`}
            </button>
          ))}
        </div>
        <label>
          Volume (lots)
          <input
            name="volume"
            type="number"
            min={instrument?.min_volume}
            max={instrument?.max_volume}
            step={instrument?.volume_step}
            aria-invalid={invalid !== ""}
            aria-describedby="volume-error"
            value={volume}
            onChange={(event) => setVolume(event.target.value)}
          />
        </label>
        {invalid && <p id="volume-error" className="error">{invalid}</p>}
        {/* A new key empties these on Esc and on a symbol change: a EURUSD stop makes no
            sense for USDJPY.
            A closed section would hide a bad price, so open it when the browser finds one. */}
        <details key={`${symbol} ${clears}`} onInvalidCapture={(event) => (event.currentTarget.open = true)}>
          <summary>Advanced (SL / TP / slippage)</summary>
          <p className="hint">Stop loss and take profit are saved but not enforced yet</p>
          <label>
            Stop loss
            <input name="stop_loss" inputMode="decimal" pattern={decimal} title="A price" />
          </label>
          <label>
            Take profit
            <input name="take_profit" inputMode="decimal" pattern={decimal} title="A price" />
          </label>
          <label>
            Max slippage (points)
            <input name="slippage" inputMode="numeric" pattern="\d+" title="A whole number" />
          </label>
        </details>
        <p className="margin">
          Margin required <b>{margin ? `${formatMoney(margin)} ${account?.currency}` : "-"}</b>
        </p>
        {tooMuch && <p className="warning">This is more than your free margin.</p>}
        <button className={`send ${side}`} disabled={waiting || !connected || invalid !== ""}>{label}</button>
        <div role="status">
          {error && <p className="error">{error}</p>}
          {sent && <p>{sent.label} {resultText(orders[sent.id])}</p>}
        </div>
      </form>
    </section>
  );
}
