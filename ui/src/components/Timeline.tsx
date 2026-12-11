import { useId, useState } from 'react';
import { formatBytes, formatTime } from '../format.ts';
import type { TimelinePoint } from '../types.ts';

interface Props {
  points: TimelinePoint[];
  bucket: 'hour' | 'day' | 'minute';
  title: string;
}

const W = 800;
const H = 180;
const PAD = { l: 8, r: 8, t: 8, b: 22 };

/** Stacked sent/received bars as SVG, with an accessible table alternative. */
export function Timeline({ points, bucket, title }: Props) {
  const [asTable, setAsTable] = useState(false);
  const id = useId();
  const max = Math.max(1, ...points.map((p) => p.tx + p.rx));
  const total = points.reduce((s, p) => s + p.tx + p.rx, 0);
  const n = Math.max(1, points.length);
  const bw = (W - PAD.l - PAD.r) / n;
  const innerH = H - PAD.t - PAD.b;
  const peak = points.reduce<TimelinePoint | null>((m, p) => (m && m.tx + m.rx >= p.tx + p.rx ? m : p), null);
  const summary = `${title}. ${formatBytes(total)} in total over ${points.length} ${bucket}s.${
    peak ? ` Peak ${formatBytes(peak.tx + peak.rx)} at ${formatTime(peak.ts, bucket)}.` : ''
  }`;

  return (
    <figure className="chart">
      <figcaption>
        <span>{title}</span>
        <button type="button" className="linklike" aria-pressed={asTable} onClick={() => setAsTable((v) => !v)}>
          {asTable ? 'Show chart' : 'Show as table'}
        </button>
      </figcaption>
      {asTable ? (
        <div className="table-wrap" tabIndex={0} role="region" aria-label={`${title} as a table`}>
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
        <svg viewBox={`0 0 ${W} ${H}`} role="img" aria-labelledby={id} preserveAspectRatio="none" className="chart-svg">
          <title id={id}>{summary}</title>
          <line x1={PAD.l} x2={W - PAD.r} y1={H - PAD.b} y2={H - PAD.b} className="axis" />
          {points.map((p, i) => {
            const rxH = (p.rx / max) * innerH;
            const txH = (p.tx / max) * innerH;
            const x = PAD.l + i * bw + bw * 0.12;
            const w = Math.max(1, bw * 0.76);
            return (
              <g key={p.ts}>
                <title>{`${formatTime(p.ts, bucket)}: received ${formatBytes(p.rx)}, sent ${formatBytes(p.tx)}`}</title>
                <rect x={x} y={H - PAD.b - rxH} width={w} height={rxH} className="bar-rx" />
                <rect x={x} y={H - PAD.b - rxH - txH} width={w} height={txH} className="bar-tx" />
              </g>
            );
          })}
        </svg>
      )}
      {!asTable && points.length > 0 && (
        <p className="axis-row" aria-hidden="true">
          <span>{formatTime(points[0]!.ts, bucket)}</span>
          <span>{formatTime(points[points.length - 1]!.ts, bucket)}</span>
        </p>
      )}
      <p className="legend" aria-hidden="true"><i className="sw rx" /> Received <i className="sw tx" /> Sent</p>
    </figure>
  );
}
