import { useEffect, useState } from "react";
import { useStore } from "../lib/store";
import { Price } from "./Price";

const staleMs = Number(import.meta.env.VITE_STALE_MS ?? 2000);

export function MarketWatch() {
  const instruments = useStore((state) => state.instruments);
  const quotes = useStore((state) => state.quotes);
  const selected = useStore((state) => state.symbol);
  const selectSymbol = useStore((state) => state.selectSymbol);
  const [now, setNow] = useState(Date.now);

  // Silence triggers no render, so check the clock ourselves
  useEffect(() => {
    const timer = setInterval(() => setNow(Date.now()), 500);
    return () => clearInterval(timer);
  }, []);

  return (
    <section className="market-watch">
      <h2>Market watch</h2>
      {Object.keys(quotes).length === 0 && <p className="hint">Waiting for prices</p>}
      <table>
        <thead>
          <tr>
            <th>Symbol</th>
            <th>Bid</th>
            <th>Ask</th>
            <th>Spread</th>
            <th>High / Low</th>
          </tr>
        </thead>
        <tbody>
          {instruments.map(({ symbol }) => {
            const quote = quotes[symbol];
            if (!quote) return null;
            const stale = now - quote.receivedAt > staleMs;
            const classes = [symbol === selected && "selected", stale && "stale"];
            return (
              <tr
                key={symbol}
                className={classes.filter(Boolean).join(" ")}
                onClick={() => selectSymbol(symbol)}
              >
                <td>
                  <button aria-pressed={symbol === selected}>{symbol}</button>
                  {stale && <span className="stale-label">Old price</span>}
                </td>
                <td><Price value={quote.bid} /></td>
                <td><Price value={quote.ask} /></td>
                <td>{quote.spread_points}</td>
                <td className="range">{quote.high}<br />{quote.low}</td>
              </tr>
            );
          })}
        </tbody>
      </table>
    </section>
  );
}
