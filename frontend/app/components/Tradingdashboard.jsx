"use client";

import React, { useState, useEffect } from "react";
import { LineChart, Line, ResponsiveContainer, YAxis } from "recharts";

const SYMBOLS = ["AAPL", "TSLA", "NVDA", "COIN"];
const STRATEGIES = ["momentum", "ma_crossover", "mean_reversion"];
const MAX_POINTS = 60;
const POLL_FALLBACK_MS = 30_000; // re-sync from /history every 30s as a safety net

const BOT_URL = process.env.NEXT_PUBLIC_BOT_URL || "https://your-bot.fly.dev";

// Labels + chart color per strategy. fast_ema/slow_ema are reused fields on
// the Rust side (mean_reversion puts mean/std_dev in those slots instead of
// an actual fast/slow pair) — this is where that gets translated back into
// something legible.
const STRATEGY_META = {
  momentum: { label: "Momentum", ind1Label: "Fast EMA", ind2Label: "Slow EMA", accent: "#34d399" },
  ma_crossover: { label: "MA Crossover", ind1Label: "Fast SMA", ind2Label: "Slow SMA", accent: "#60a5fa" },
  mean_reversion: { label: "Mean Reversion", ind1Label: "Mean", ind2Label: "Std Dev", accent: "#c084fc" },
};

function keyFor(symbol, strategy) {
  return `${symbol}:${strategy}`;
}

// Turns a raw /history or /stream snapshot (keyed by "SYMBOL:strategy") into
// { [symbol]: { [strategy]: point[] } } for easy per-card lookup.
function normalizeSnapshot(raw) {
  const out = {};
  for (const [key, events] of Object.entries(raw)) {
    const [symbol, strategy] = key.split(":");
    if (!out[symbol]) out[symbol] = {};
    out[symbol][strategy] = events.map((e, i) => toPoint(e, i));
  }
  return out;
}

function toPoint(event, t) {
  return {
    t,
    price: event.price,
    ind1: event.fast_ema,
    ind2: event.slow_ema,
    signal: event.signal,
    stats: event.stats,
  };
}

// Appends one live StrategyEvent onto the right symbol+strategy series,
// trimming to MAX_POINTS. Deterministic — no Math.random/Date.now involved,
// so this is safe to run on both server and client without hydration
// mismatches.
function appendEvent(history, event) {
  const symbolBucket = history[event.symbol] ?? {};
  const series = symbolBucket[event.strategy] ?? [];
  const point = toPoint(event, series.length ? series[series.length - 1].t + 1 : 0);
  const trimmed = [...series, point].slice(-MAX_POINTS);
  return {
    ...history,
    [event.symbol]: { ...symbolBucket, [event.strategy]: trimmed },
  };
}

// Reads current position state off the signal history itself rather than
// guessing from indicator values — works the same way for all three
// strategies, since Enter/Exit mean the same thing regardless of what
// produced them.
function derivePositionState(series) {
  for (let i = series.length - 1; i >= 0; i--) {
    if (series[i].signal === "Enter") return true;
    if (series[i].signal === "Exit") return false;
  }
  return false;
}

function useLiveStream() {
  // Start empty — identical on server and client render, so no hydration
  // mismatch. Real data only arrives after mount, client-side only.
  const [history, setHistory] = useState({});
  const [logs, setLogs] = useState([]);

  useEffect(() => {
    let cancelled = false;

    const loadSnapshot = () => {
      fetch(`${BOT_URL}/history`)
        .then((r) => r.json())
        .then((snapshot) => {
          if (!cancelled) setHistory(normalizeSnapshot(snapshot));
        })
        .catch((err) => console.error("failed to load /history", err));
    };

    loadSnapshot();

    const es = new EventSource(`${BOT_URL}/stream`);
    es.onmessage = (e) => {
      const event = JSON.parse(e.data); // StrategyEvent from Rust
      setHistory((prev) => appendEvent(prev, event));
      if (event.signal !== "Hold") {
        setLogs((prev) => [{ ...event, ts: Date.now() }, ...prev].slice(0, 200));
      }
    };
    es.onerror = () => {
      // EventSource auto-reconnects on its own; the interval below is just
      // a belt-and-suspenders re-sync in case a gap slips through.
    };

    // Fallback poll: periodically re-pull the full snapshot in case the SSE
    // connection dropped silently without the browser catching it.
    const interval = setInterval(loadSnapshot, POLL_FALLBACK_MS);

    return () => {
      cancelled = true;
      es.close();
      clearInterval(interval);
    };
  }, []);

  return { history, logs };
}

function StatChip({ label, value, tone }) {
  const toneClass =
    tone === "up" ? "text-emerald-400" : tone === "down" ? "text-red-400" : "text-slate-400";
  return (
    <div className="flex flex-col items-center px-2">
      <span className="font-mono text-[9px] uppercase tracking-wider text-slate-600">{label}</span>
      <span className={`font-mono text-xs tabular-nums ${toneClass}`}>{value}</span>
    </div>
  );
}

function StrategyTab({ strategy, series, active, onClick }) {
  const meta = STRATEGY_META[strategy];
  const last = series?.[series.length - 1];
  const pnl = last?.stats?.total_pnl ?? 0;
  const tone = pnl > 0 ? "up" : pnl < 0 ? "down" : "neutral";
  const dotClass = tone === "up" ? "bg-emerald-500" : tone === "down" ? "bg-red-500" : "bg-slate-600";

  return (
    <button
      onClick={onClick}
      className={`flex items-center gap-1.5 px-2.5 py-1 rounded font-mono text-[10px] uppercase tracking-wider transition-colors ${
        active ? "bg-slate-800 text-slate-200" : "text-slate-500 hover:text-slate-300"
      }`}
    >
      <span className={`h-1.5 w-1.5 rounded-full ${dotClass}`} />
      {meta.label}
    </button>
  );
}

function SymbolCard({ symbol, strategyData }) {
  const [activeStrategy, setActiveStrategy] = useState("momentum");
  const series = strategyData?.[activeStrategy];
  const meta = STRATEGY_META[activeStrategy];

  const hasAnyData = STRATEGIES.some((s) => strategyData?.[s]?.length);
  if (!hasAnyData) {
    return (
      <div className="bg-slate-900 border border-slate-800 rounded-lg p-4 flex items-center justify-center h-56">
        <span className="font-mono text-xs text-slate-600">{symbol} — waiting for data…</span>
      </div>
    );
  }

  const last = series?.[series.length - 1];
  const prev = series?.[series.length - 2] ?? last;
  const change = last ? last.price - prev.price : 0;
  const up = change >= 0;
  const inPosition = series ? derivePositionState(series) : false;
  const stats = last?.stats;

  return (
    <div className="bg-slate-900 border border-slate-800 rounded-lg p-4 flex flex-col gap-3">
      <div className="flex items-start justify-between">
        <div>
          <div className="font-mono text-sm text-slate-400 tracking-wide">{symbol}</div>
          {last ? (
            <div className="font-mono text-2xl text-slate-100 tabular-nums">
              ${last.price.toFixed(2)}
            </div>
          ) : (
            <div className="font-mono text-2xl text-slate-700">—</div>
          )}
        </div>
        {last && (
          <div className="text-right">
            <span
              className={`font-mono text-xs px-2 py-0.5 rounded ${
                up ? "text-emerald-400 bg-emerald-950" : "text-red-400 bg-red-950"
              }`}
            >
              {up ? "+" : ""}
              {change.toFixed(2)}
            </span>
            <div
              className={`mt-2 font-mono text-[10px] uppercase tracking-wider ${
                inPosition ? "text-amber-400" : "text-slate-600"
              }`}
            >
              {inPosition ? "● in position" : "flat"}
            </div>
          </div>
        )}
      </div>

      {/* Strategy tabs — quick-glance pnl dot per strategy, click to inspect */}
      <div className="flex gap-1 border-b border-slate-800 pb-2">
        {STRATEGIES.map((strategy) => (
          <StrategyTab
            key={strategy}
            strategy={strategy}
            series={strategyData?.[strategy]}
            active={activeStrategy === strategy}
            onClick={() => setActiveStrategy(strategy)}
          />
        ))}
      </div>

      {series && series.length > 0 ? (
        <>
          <div className="flex items-center gap-3 font-mono text-[10px] text-slate-500">
            <span className="flex items-center gap-1">
              <span className="h-1.5 w-1.5 rounded-full" style={{ background: meta.accent }} />
              {meta.ind1Label}
            </span>
            <span className="flex items-center gap-1">
              <span className="h-1.5 w-1.5 rounded-full bg-red-400" />
              {meta.ind2Label}
            </span>
          </div>

          <div className="h-16">
            <ResponsiveContainer width="100%" height="100%">
              <LineChart data={series}>
                <YAxis hide domain={["dataMin", "dataMax"]} />
                <Line type="monotone" dataKey="price" stroke="#e2e8f0" strokeWidth={1.5} dot={false} isAnimationActive={false} />
                <Line type="monotone" dataKey="ind1" stroke={meta.accent} strokeWidth={1} dot={false} isAnimationActive={false} />
                <Line type="monotone" dataKey="ind2" stroke="#f87171" strokeWidth={1} dot={false} isAnimationActive={false} />
              </LineChart>
            </ResponsiveContainer>
          </div>

          {stats && (
            <div className="flex justify-between border-t border-slate-800 pt-2">
              <StatChip label="Win rate" value={`${(stats.win_rate * 100).toFixed(0)}%`} />
              <StatChip label="Trades" value={stats.trades_closed} />
              <StatChip
                label="Total P&L"
                value={`${stats.total_pnl >= 0 ? "+" : ""}${stats.total_pnl.toFixed(2)}`}
                tone={stats.total_pnl > 0 ? "up" : stats.total_pnl < 0 ? "down" : "neutral"}
              />
              <StatChip
                label="Open P&L"
                value={`${stats.open_pnl >= 0 ? "+" : ""}${stats.open_pnl.toFixed(2)}`}
                tone={stats.open_pnl > 0 ? "up" : stats.open_pnl < 0 ? "down" : "neutral"}
              />
            </div>
          )}
        </>
      ) : (
        <div className="h-16 flex items-center justify-center font-mono text-[10px] text-slate-700">
          {meta.label} — waiting for data…
        </div>
      )}
    </div>
  );
}

function LogPanel({ logs }) {
  return (
    <div className="bg-slate-900 border border-slate-800 rounded-lg flex flex-col h-full">
      <div className="px-4 py-3 border-b border-slate-800 font-mono text-xs text-slate-500 uppercase tracking-wider">
        Signal log
      </div>
      <div className="flex-1 overflow-y-auto px-4 py-2 space-y-1.5">
        {logs.length === 0 && (
          <div className="text-slate-600 text-sm font-mono py-6 text-center">waiting for signals…</div>
        )}
        {logs.map((log, i) => (
          <div key={i} className="flex items-center justify-between font-mono text-xs py-1 border-b border-slate-800/50">
            <span className="text-slate-500">
              {new Date(log.ts).toLocaleTimeString([], { hour12: false })}
            </span>
            <span className="text-slate-300">{log.symbol}</span>
            <span className="text-slate-600 text-[10px] uppercase">{STRATEGY_META[log.strategy]?.label ?? log.strategy}</span>
            <span className={log.signal === "Enter" ? "text-emerald-400" : "text-red-400"}>
              {log.signal === "Enter" ? "BUY" : "SELL"}
            </span>
            <span className="text-slate-400 tabular-nums">${log.price.toFixed(2)}</span>
          </div>
        ))}
      </div>
    </div>
  );
}

export default function TradingDashboard() {
  const { history, logs } = useLiveStream();

  return (
    <div className="min-h-screen bg-slate-950 p-6">
      <div className="max-w-6xl mx-auto flex flex-col gap-6">
        <div className="flex items-center gap-3">
          <span className="relative flex h-2.5 w-2.5">
            <span className="animate-ping absolute inline-flex h-full w-full rounded-full bg-emerald-400 opacity-75"></span>
            <span className="relative inline-flex rounded-full h-2.5 w-2.5 bg-emerald-500"></span>
          </span>
          <h1 className="font-mono text-slate-200 text-sm uppercase tracking-widest">
            Multi-Strategy Bot — Live
          </h1>
        </div>

        <div className="grid grid-cols-1 sm:grid-cols-2 gap-4">
          {SYMBOLS.map((symbol) => (
            <SymbolCard key={symbol} symbol={symbol} strategyData={history[symbol]} />
          ))}
        </div>

        <div className="h-72">
          <LogPanel logs={logs} />
        </div>
      </div>
    </div>
  );
}