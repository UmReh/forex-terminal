import { useState } from "react";
import type { FormEvent } from "react";
import Decimal from "decimal.js";
import { RequestError } from "../api/types";
import type { OrderRequest, OrderUpdate, Side } from "../api/types";
import { marginFor } from "../lib/money";
import { useStore } from "../lib/store";

const decimal = "\\d+(\\.\\d+)?";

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
  const [volume, setVolume] = useState("0.10");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [sent, setSent] = useState<{ id: string; label: string } | null>(null);

  const label = `${side === "buy" ? "Buy" : "Sell"} ${volume} ${symbol}`;
  const validVolume = new RegExp(`^${decimal}$`).test(volume);
  const price = side === "buy" ? quote?.ask : quote?.bid;
  const margin =
    instrument && account && price && validVolume
      ? marginFor(instrument, volume, price, account.leverage)
      : null;
  const tooMuch = margin && account && new Decimal(margin).greaterThan(account.free_margin);

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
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

  return (
    <section className="order">
      <h2>New {symbol} order</h2>
      <form onSubmit={submit}>
        <div className="sides">
          {(["buy", "sell"] as const).map((option) => (
            <button
              key={option}
              type="button"
              className={option}
              aria-pressed={side === option}
              onClick={() => setSide(option)}
            >
              {option === "buy" ? "Buy" : "Sell"}
            </button>
          ))}
        </div>
        <label>
          Volume (lots)
          <input
            name="volume"
            inputMode="decimal"
            pattern={decimal}
            title="A number such as 0.10"
            required
            value={volume}
            onChange={(event) => setVolume(event.target.value)}
          />
        </label>
        {/* The key empties these on a symbol change: a EURUSD stop makes no sense for USDJPY */}
        <fieldset key={symbol}>
          <legend>Optional, saved but not enforced yet</legend>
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
        </fieldset>
        <p className="margin">
          Margin required <b>{margin ? `${margin} ${account?.currency}` : "-"}</b>
        </p>
        {tooMuch && <p className="warning">This is more than your free margin.</p>}
        <button className={`send ${side}`} disabled={busy || !connected}>{label}</button>
        <div role="status">
          {error && <p className="error">{error}</p>}
          {sent && <p>{sent.label} {resultText(orders[sent.id])}</p>}
        </div>
      </form>
    </section>
  );
}
