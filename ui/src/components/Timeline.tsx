import { useId, useState, type KeyboardEvent, type PointerEvent, type ReactNode } from 'react';
import { formatBytes, formatTime } from '../format.ts';
import type { TimelinePoint } from '../types.ts';

interface Props {
  points: TimelinePoint[];
  bucket: 'hour' | 'day' | 'minute';
  /** Plain-text name used for the accessible summary. */
  label: string;
  /** Visible heading, rendered inside the panel header. */
  heading: ReactNode;
  /** Extra legend items (for example the app count). */
  extra?: ReactNode;
}

const W = 800;
const H = 220;
const PAD = { l: 4, r: 4, t: 10, b: 4 };

/** Stacked received/sent bars. Hover or arrow keys read one bar; a table view is one click away. */
export function Timeline({ points, bucket, label, heading, extra }: Props) {
  const [asTable, setAsTable] = useState(false);
  const [pick, setPick] = useState<number | null>(null);
  const [kbd, setKbd] = useState(false);
  const id = useId();

  const max = Math.max(1, ...points.map((p) => p.tx + p.rx));
  const rx = points.reduce((s, p) => s + p.rx, 0);
  const tx = points.reduce((s, p) => s + p.tx, 0);
  const n = Math.max(1, points.length);
  const bw = (W - PAD.l - PAD.r) / n;
  const innerH = H - PAD.t - PAD.b;
  const peak = points.reduce<TimelinePoint | null>((m, p) => (m && m.tx + m.rx >= p.tx + p.rx ? m : p), null);
  const summary = `${label}. ${formatBytes(rx + tx)} in total over ${points.length} ${bucket}s.${
    peak ? ` Peak ${formatBytes(peak.tx + peak.rx)} at ${formatTime(peak.ts, bucket)}.` : ''
  }`;
  const at = pick !== null ? points[pick] : undefined;

  function onMove(e: PointerEvent<HTMLDivElement>) {
    const svg = e.currentTarget.querySelector('svg');
    if (!svg) return;
    const r = svg.getBoundingClientRect();
    const x = ((e.clientX - r.left) / r.width) * W - PAD.l;
    const i = Math.floor(x / bw);
    setKbd(false);
    setPick(i >= 0 && i < points.length ? i : null);
  }

  function onKey(e: KeyboardEvent<HTMLDivElement>) {
    const last = points.length - 1;
    const cur = pick ?? (e.key === 'ArrowLeft' ? last + 1 : -1);
    const next = e.key === 'ArrowRight' ? Math.min(last, cur + 1) : e.key === 'ArrowLeft' ? Math.max(0, cur - 1) : e.key === 'Home' ? 0 : e.key === 'End' ? last : null;
    if (next === null) return;
    e.preventDefault();
    setKbd(true);
    setPick(next);
  }

  return (
    <figure className="panel chart">
      <figcaption className="panel-head">
        {heading}
        <p className="legend">
          <span><i className="sw rx" />Received <b>{formatBytes(rx)}</b></span>
          <span><i className="sw tx" />Sent <b>{formatBytes(tx)}</b></span>
          {extra}
        </p>
      </figcaption>

      {asTable ? (
        <div className="table-wrap" tabIndex={0} role="region" aria-label={`${label} as a table`}>
          <table className="data">
            <thead>
              <tr><th scope="col">Time</th><th scope="col" className="num">Sent</th><th scope="col" className="num">Received</th></tr>
            </thead>
            <tbody>
              {points.map((p) => (
                <tr key={p.ts}>
                  <th scope="row">{formatTime(p.ts, bucket)}</th>
                  <td className="num">{formatBytes(p.tx)}</td>
                  <td className="num">{formatBytes(p.rx)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      ) : (
        <>
          <div
            className="chart-body"
            tabIndex={0}
            role="group"
            aria-label={`${summary} Use the left and right arrow keys to read each bar.`}
            onPointerMove={onMove}
            onPointerLeave={() => setPick(null)}
            onKeyDown={onKey}
            onBlur={() => setPick(null)}
          >
            <svg viewBox={`0 0 ${W} ${H}`} className="chart-svg" preserveAspectRatio="none" aria-labelledby={id} role="img">
              <title id={id}>{summary}</title>
              {[0.25, 0.5, 0.75].map((f) => (
                <line key={f} x1={PAD.l} x2={W - PAD.r} y1={PAD.t + innerH * f} y2={PAD.t + innerH * f} className="grid-line" />
              ))}
              <line x1={PAD.l} x2={W - PAD.r} y1={H - PAD.b} y2={H - PAD.b} className="axis" />
              {pick !== null && <rect className="bar-hl" x={PAD.l + pick * bw} y={0} width={bw} height={H - PAD.b} />}
              {points.map((p, i) => {
                const rxH = (p.rx / max) * innerH;
                const txH = (p.tx / max) * innerH;
                const x = PAD.l + i * bw + bw * 0.14;
                const w = Math.max(1.5, bw * 0.72);
                const delay = { animationDelay: `${Math.min(i * 12, 360)}ms` };
                return (
                  <g key={p.ts}>
                    <rect x={x} y={H - PAD.b - rxH} width={w} height={rxH} rx={Math.min(2, w / 2)} className="bar-rx" style={delay} />
                    <rect x={x} y={H - PAD.b - rxH - txH} width={w} height={txH} rx={Math.min(2, w / 2)} className="bar-tx" style={delay} />
                  </g>
                );
              })}
            </svg>
          </div>
          {points.length > 0 && (
            <p className="axis-row" aria-hidden="true">
              <span>{formatTime(points[0]!.ts, bucket)}</span>
              <span>{formatTime(points[points.length - 1]!.ts, bucket)}</span>
            </p>
          )}
          <p className="readout" aria-live={kbd ? 'polite' : 'off'}>
            {at ? (
              <>
                <b>{formatTime(at.ts, bucket)}</b> · received <b>{formatBytes(at.rx)}</b> · sent <b>{formatBytes(at.tx)}</b>
              </>
            ) : peak ? (
              <>Peak <b>{formatBytes(peak.tx + peak.rx)}</b> at {formatTime(peak.ts, bucket)}. Hover or use arrow keys to read a bar.</>
            ) : null}
          </p>
        </>
      )}
      <div className="chart-tools">
        <button type="button" className="linklike" aria-pressed={asTable} onClick={() => setAsTable((v) => !v)}>
          {asTable ? 'Show chart' : 'Show as table'}
        </button>
      </div>
    </figure>
  );
}
