import { useEffect, useRef } from "react";
import { CandlestickSeries, createChart } from "lightweight-charts";
import type { AutoscaleInfoProvider, ISeriesApi, UTCTimestamp } from "lightweight-charts";
import type { Candle } from "../api/types";
import { averageEntry } from "../lib/money";
import { useStore } from "../lib/store";

const up = "#45c08f";
const down = "#f27474";
const line = "#2b3a49";

const noCandles: Candle[] = [];

// The chart library only draws JS numbers. These are for pixels, never for calculations.
const toPoint = (candle: Candle) => ({
  time: (Date.parse(candle.time) / 1000) as UTCTimestamp,
  open: Number(candle.open),
  high: Number(candle.high),
  low: Number(candle.low),
  close: Number(candle.close),
});

function newChart(container: HTMLElement) {
  const chart = createChart(container, {
    autoSize: true,
    layout: {
      background: { color: "transparent" },
      textColor: "#9fb0c0",
      attributionLogo: false, // The licence then needs the credit in Login.tsx
      fontFamily: "Bahnschrift, system-ui, sans-serif",
    },
    grid: { vertLines: { color: line }, horzLines: { color: line } },
    rightPriceScale: { borderColor: line },
    timeScale: { borderColor: line, timeVisible: true, secondsVisible: false, barSpacing: 6, rightOffset: 3 },
  });
  const colours = { upColor: up, wickUpColor: up, downColor: down, wickDownColor: down };
  return { chart, series: chart.addSeries(CandlestickSeries, { ...colours, borderVisible: false }) };
}

export function PriceChart() {
  const symbol = useStore((state) => state.symbol);
  const digits = useStore((state) => state.instruments.find((i) => i.symbol === symbol)?.digits);
  const candles = useStore((state) => state.candles[symbol] ?? noCandles);
  const positions = useStore((state) => state.positions);
  const historyFailed = useStore((state) => state.historyFailed);
  const container = useRef<HTMLDivElement>(null);
  const seriesRef = useRef<ISeriesApi<"Candlestick"> | null>(null);

  useEffect(() => {
    const { chart, series } = newChart(container.current!);
    seriesRef.current = series;
    return () => {
      seriesRef.current = null;
      chart.remove();
    };
  }, []);

  useEffect(() => {
    if (digits === undefined) return;
    const priceFormat = { type: "price" as const, precision: digits, minMove: 10 ** -digits };
    seriesRef.current?.applyOptions({ priceFormat });
  }, [digits]);

  useEffect(() => {
    seriesRef.current?.setData(candles.map(toPoint));
  }, [candles]);

  useEffect(() => {
    const series = seriesRef.current;
    if (!series || digits === undefined) return;
    // One line per side, however many positions are open
    const entries = (["buy", "sell"] as const).flatMap((side) => {
      const open = positions.filter((p) => p.symbol === symbol && p.side === side);
      return open.length > 0 ? [{ side, ...averageEntry(open, digits) }] : [];
    });
    const prices = entries.map((entry) => Number(entry.price));

    const lines = entries.map(({ side, volume, price }) =>
      series.createPriceLine({
        price: Number(price),
        color: side === "buy" ? up : down,
        title: `${side === "buy" ? "Buy" : "Sell"} ${volume} @ ${price}`,
      }),
    );
    // The chart fits itself to the candles only, which would leave entry lines out of view
    const fitEntriesToo: AutoscaleInfoProvider = (fitCandles) => {
      const range = fitCandles()?.priceRange;
      if (!range) return null;
      const minValue = Math.min(range.minValue, ...prices);
      const maxValue = Math.max(range.maxValue, ...prices);
      return { priceRange: { minValue, maxValue } };
    };
    series.applyOptions({ autoscaleInfoProvider: fitEntriesToo });
    return () => {
      // On logout the chart is removed first, and its lines go with it
      if (seriesRef.current) lines.forEach((entry) => series.removePriceLine(entry));
    };
  }, [positions, symbol, digits]);

  return (
    <section className="chart">
      <h2>{symbol} chart, 1 minute, UTC</h2>
      {historyFailed && <p className="warning">Price history did not load. Showing live prices only.</p>}
      {!historyFailed && candles.length === 0 && <p className="hint">Loading chart</p>}
      <div ref={container} className="canvas" />
    </section>
  );
}
