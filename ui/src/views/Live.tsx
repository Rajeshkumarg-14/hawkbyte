import { useId, useState } from 'react';
import { Avatar } from '../components/Avatar.tsx';
import { Icon } from '../components/Icon.tsx';
import { SkeletonBlock } from '../components/Skeleton.tsx';
import { areaPath, ceilingFor, linePath, stepOf, type Geometry } from '../chart.ts';
import { formatBitsPerSec, formatBytes, formatTime, niceCeil, percentOf, splitBitsPerSec } from '../format.ts';
import { usePolled, useTween, useWidth } from '../hooks.ts';
import { ipc } from '../ipc.ts';
import type { BudgetView, LiveView, SpeedPoint, Today } from '../types.ts';

type Goto = (tab: 'diagnostics' | 'budget') => void;

export function Live({ onGoto }: { onGoto: Goto }) {
  const [paused, setPaused] = useState(false);
  const live = usePolled(ipc.live, 1000, !paused);
  const today = usePolled(ipc.today, 15_000);
  const cap = usePolled(ipc.budget, 30_000);

  return (
    <section aria-label="Live">
      <div className="live-bar">
        <p className="hint">
          {paused ? 'Paused.' : 'Updating every second.'} Speeds are in bits per second, totals in bytes.
          {live.error && live.data && <span className="danger" role="status"> Live updates are retrying…</span>}
        </p>
        <button type="button" className="btn" aria-pressed={paused} onClick={() => setPaused((p) => !p)}>
          <Icon name={paused ? 'play' : 'pause'} size={16} /> {paused ? 'Resume' : 'Pause'}
        </button>
      </div>

      {live.error && !live.data ? (
        <div className="state state-error" role="alert">
          <span className="state-icon"><Icon name="alert" size={24} /></span>
          <strong>Live data is unavailable</strong>
          <span>{live.error}</span>
          <span>Hawkbyte will keep trying.</span>
        </div>
      ) : (
        <div className="widgets">
          <SpeedWidget data={live.data} />
          <TopWidget data={live.data} onGoto={onGoto} />
          <TodayWidget today={today.data} />
          <CapWidget cap={cap.data} onGoto={onGoto} />
        </div>
      )}
    </section>
  );
}

function WidgetHead({ id, title, aside }: { id: string; title: string; aside?: string | undefined }) {
  return (
    <header className="widget-head">
      <h2 id={id}>{title}</h2>
      {aside && <span className="pill-sm">{aside}</span>}
    </header>
  );
}

/* ---------------------------------------------------------------- speed */

function SpeedWidget({ data }: { data: LiveView | null }) {
  const rx = splitBitsPerSec(useTween(data?.rx ?? 0));
  const tx = splitBitsPerSec(useTween(data?.tx ?? 0));
  return (
    <section className="panel widget w-speed" aria-labelledby="w-speed">
      <WidgetHead id="w-speed" title="Internet speed" aside={data ? (data.network?.name ?? 'Offline') : undefined} />
      {data === null ? (
        <SkeletonBlock lines={4} />
      ) : (
        <>
          <div className="speed-nums">
            <div>
              <span className="lbl"><i className="sw rx" />Download</span>
              <p className="big"><strong>{rx.value}</strong> <span>{rx.unit}</span></p>
            </div>
            <div>
              <span className="lbl"><i className="sw tx" />Upload</span>
              <p className="big"><strong>{tx.value}</strong> <span>{tx.unit}</span></p>
            </div>
          </div>
          <SpeedChart history={data.history} />
        </>
      )}
    </section>
  );
}

const CHART_H = 150;

function SpeedChart({ history }: { history: SpeedPoint[] }) {
  const [wrap, measured] = useWidth<HTMLDivElement>();
  const clipId = useId();
  const width = Math.max(240, measured || 240);
  const rx = history.map((p) => p.rx);
  const tx = history.map((p) => p.tx);
  const max = ceilingFor([...rx, ...tx], 125_000, niceCeil); // at least about 1 Mbps, 1-2-5 steps
  const g: Geometry = { width, height: CHART_H, max, pad: 4 };
  const newest = history[history.length - 1]?.t ?? 0;
  return (
    <div className="speed-chart" ref={wrap}>
      <span className="y-label">{formatBitsPerSec(max)}</span>
      <svg width={width} height={CHART_H} viewBox={`0 0 ${width} ${CHART_H}`} role="img" aria-label="Live download and upload speed over the last 90 seconds">
        <defs>
          <clipPath id={clipId}><rect x={0} y={0} width={width} height={CHART_H} /></clipPath>
          <linearGradient id={`${clipId}-fade`} x1="0" y1="0" x2="0" y2="1">
            <stop offset="0" className="stop-top" />
            <stop offset="1" className="stop-bottom" />
          </linearGradient>
        </defs>
        {[0.5, 1].map((f) => (
          <line key={f} x1={0} x2={width} y1={CHART_H - f * (CHART_H - 8) - 4} y2={CHART_H - f * (CHART_H - 8) - 4} className="grid-line" />
        ))}
        <g clipPath={`url(#${clipId})`}>
          {/* Re-keyed every second so the whole trace glides left by one step instead of jumping. */}
          <g key={newest} className="glide" style={{ ['--step' as string]: `${stepOf(width)}px` }}>
            <path d={areaPath(rx, g)} fill={`url(#${clipId}-fade)`} />
            <path d={linePath(rx, g)} className="line-rx" />
            <path d={linePath(tx, g)} className="line-tx" />
          </g>
        </g>
      </svg>
      <span className="y-label y-zero">0</span>
    </div>
  );
}

/* ---------------------------------------------------------------- top apps */

const ROW = 52;
const TOP_N = 5;

function TopWidget({ data, onGoto }: { data: LiveView | null; onGoto: Goto }) {
  const top = data?.top ?? [];
  const peak = Math.max(1, ...top.map((a) => a.rx + a.tx));
  return (
    <section className="panel widget w-top" aria-labelledby="w-top">
      <WidgetHead id="w-top" title="Using the most right now" aside={data?.capture === 'running' ? 'last few seconds' : undefined} />
      {data === null ? (
        <SkeletonBlock lines={4} />
      ) : data.capture !== 'running' ? (
        <div className="top-empty">
          <GhostRows />
          <div className="widget-empty">
            <p>See which apps are using your connection right now.</p>
            <p className="hint">This needs full capture, which asks for administrator permission once.</p>
            <button type="button" className="btn primary" onClick={() => onGoto('diagnostics')}>
              <Icon name="shield" size={16} /> Start full capture
            </button>
          </div>
        </div>
      ) : top.length === 0 ? (
        <div className="top-empty"><GhostRows /><div className="widget-empty"><p>Quiet right now.</p><p className="hint">No app has used the internet in the last few seconds.</p></div></div>
      ) : (
        <ol className="toplist" style={{ height: ROW * TOP_N }}>
          {top.map((a, i) => (
            <li key={a.path} className="toprow" style={{ transform: `translateY(${i * ROW}px)`, height: ROW }}>
              <span className="rank" aria-hidden="true">{i + 1}</span>
              <Avatar name={a.name} />
              <span className="topinfo">
                <span className="topname" title={a.path}>{a.name}</span>
                <span className="bartrack" aria-hidden="true"><i style={{ transform: `scaleX(${Math.max(0.02, (a.rx + a.tx) / peak)})` }} /></span>
              </span>
              <span className="toprate" title={`Download ${formatBitsPerSec(a.rx)}, upload ${formatBitsPerSec(a.tx)}`}>{formatBitsPerSec(a.rx + a.tx)}</span>
            </li>
          ))}
        </ol>
      )}
    </section>
  );
}

/** Outline of the five rows that will appear here: decoration only, no invented app names or numbers. */
function GhostRows() {
  return (
    <ol className="ghost" aria-hidden="true">
      {Array.from({ length: TOP_N }, (_, i) => <li key={i}><i /><span><b /><em /></span></li>)}
    </ol>
  );
}

/* ---------------------------------------------------------------- today & cap */

function TodayWidget({ today }: { today: Today | null }) {
  const total = today ? today.rx + today.tx : 0;
  return (
    <section className="panel widget w-today" aria-labelledby="w-today">
      <WidgetHead id="w-today" title="Used today" />
      {today === null ? (
        <SkeletonBlock lines={2} />
      ) : (
        <>
          <p className="big"><strong>{formatBytes(total)}</strong></p>
          <div className="split" role="img" aria-label={`Received ${formatBytes(today.rx)}, sent ${formatBytes(today.tx)}`}>
            <i className="rx" style={{ flexGrow: Math.max(today.rx, 1) }} />
            <i className="tx" style={{ flexGrow: Math.max(today.tx, 1) }} />
          </div>
          <p className="legend">
            <span><i className="sw rx" />Received <b>{formatBytes(today.rx)}</b></span>
            <span><i className="sw tx" />Sent <b>{formatBytes(today.tx)}</b></span>
          </p>
          <p className="hint">Since {formatTime(today.since, 'minute')}. Counted from your adapter, so it works without admin rights.</p>
        </>
      )}
    </section>
  );
}

function CapWidget({ cap, onGoto }: { cap: BudgetView | null; onGoto: Goto }) {
  return (
    <section className="panel widget w-cap" aria-labelledby="w-cap">
      <WidgetHead id="w-cap" title="Data cap" />
      {cap === null ? (
        <SkeletonBlock lines={2} />
      ) : cap.budget ? (
        <>
          <div className="gauge" role="progressbar" aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.min(100, cap.percent)} aria-label="Data cap used">
            <svg viewBox="0 0 120 70" aria-hidden="true">
              <path className="gauge-track" d="M10 62a50 50 0 0 1 100 0" />
              <path className={cap.over ? 'gauge-fill over' : cap.percent >= 80 ? 'gauge-fill warn' : 'gauge-fill'} d="M10 62a50 50 0 0 1 100 0" pathLength={100} style={{ strokeDasharray: `${Math.min(100, percentOf(cap.used, cap.budget.cap_bytes))} 100` }} />
            </svg>
            <p><strong>{cap.percent}%</strong> <span>used</span></p>
          </div>
          <p className="hint">{formatBytes(cap.used)} of {formatBytes(cap.budget.cap_bytes)}{cap.over ? ' · over the cap' : ''}</p>
          <button type="button" className="btn" onClick={() => onGoto('budget')}>Manage cap</button>
        </>
      ) : (
        <div className="widget-empty">
          <p>No cap set.</p>
          <p className="hint">Track a hotspot quota and get warned before you run out.</p>
          <button type="button" className="btn" onClick={() => onGoto('budget')}>Set a cap</button>
        </div>
      )}
    </section>
  );
}
