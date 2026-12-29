import { useState } from "react";
import Decimal from "decimal.js";
import { RequestError } from "../api/types";
import type { Position } from "../api/types";
import { formatMoney, toCents } from "../lib/money";
import { useStore } from "../lib/store";

const colour = (amount: string) => (amount.startsWith("-") ? "loss" : "gain");

function Row({ position }: { position: Position }) {
  const closePosition = useStore((state) => state.closePosition);
  const orders = useStore((state) => state.orders);
  const [closing, setClosing] = useState(false);
  const [orderId, setOrderId] = useState("");
  const [error, setError] = useState("");
  // The row disappears once the closing order fills. If it is rejected, allow another try.
  const waiting = closing && orders[orderId]?.status !== "rejected";

  async function close() {
    setClosing(true);
    setOrderId("");
    setError("");
    try {
      setOrderId((await closePosition(position.position_id)).order_id);
    } catch (cause) {
      setError(cause instanceof RequestError ? cause.message : "No reply from the server");
      setClosing(false);
    }
  }

  return (
    <tr>
      <td>{position.symbol}</td>
      <td>{position.side === "buy" ? "Buy" : "Sell"}</td>
      <td>{position.volume}</td>
      <td>{position.open_price}</td>
      <td>{position.current_price}</td>
      <td className={colour(position.unrealized_pnl)}>{formatMoney(position.unrealized_pnl)}</td>
      <td>
        {error && <span className="error" role="alert">{error} </span>}
        <button onClick={close} disabled={waiting}>{waiting ? "Closing" : "Close"}</button>
      </td>
    </tr>
  );
}

export function Positions() {
  const positions = useStore((state) => state.positions);
  const account = useStore((state) => state.account);
  const total = toCents(Decimal.sum(0, ...positions.map((position) => position.unrealized_pnl)));
  const volume = Decimal.sum(0, ...positions.map((position) => position.volume)).toFixed(2);

  return (
    <section className="positions">
      <h2>Positions</h2>
      {positions.length === 0 ? (
        <p className="hint">
          {account ? "No open positions. Place an order to open one." : "Loading positions"}
        </p>
      ) : (
        <div className="scroll">
          <table>
            <thead>
              <tr>
                <th>Symbol</th>
                <th>Side</th>
                <th>Volume</th>
                <th>Open price</th>
                <th>Current price</th>
                <th>P&L ({account?.currency})</th>
                <th />
              </tr>
            </thead>
            <tbody>
              {positions.map((position) => (
                <Row key={position.position_id} position={position} />
              ))}
            </tbody>
            <tfoot>
              <tr>
                <td colSpan={2}>Total</td>
                <td>{volume}</td>
                <td colSpan={2} />
                <td className={colour(total)}>{formatMoney(total)}</td>
                <td />
              </tr>
            </tfoot>
          </table>
        </div>
      )}
    </section>
  );
}
