import { useMemo, useState } from 'react';
import { StateView } from '../components/StateView.tsx';
import { avatarHue, formatBytes, formatDuration, formatTime, protoName, truncate, visibleWindow } from '../format.ts';
import { useAsync, useWidth } from '../hooks.ts';
import { ipc } from '../ipc.ts';
import type { Range, SpanRow } from '../types.ts';

const ROW = 30;
const VIEW_H = 440;
const AXIS_H = 26;

/** One hue per app, mid lightness so bars read on both light and dark surfaces. */
function colorFor(appName: string): string {
  return `hsl(${avatarHue(appName)} 62% 48%)`;
}

export function Waterfall({ range }: { range: Range }) {
  const [appId, setAppId] = useState<number | undefined>(undefined);
  const [apps] = useAsync(() => ipc.usageByApp(range, undefined, 50), [range.from, range.to]);
  const [spans, reload] = useAsync(() => ipc.spans(range, appId), [range.from, range.to, appId]);

  return (
    <section aria-label="Connection waterfall">
      <p className="hint">Each bar is one connection: when it started, how long it stayed active and how much it moved. Earliest first.</p>
      <label className="field inline">
        <span>App</span>
        <select value={appId ?? ''} onChange={(e) => setAppId(e.target.value ? Number(e.target.value) : undefined)}>
          <option value="">All apps</option>
          {(apps.data ?? []).map((a) => <option key={a.app_id} value={a.app_id}>{a.name}</option>)}
        </select>
      </label>
      <StateView result={spans} onRetry={reload} skeleton="rows" isEmpty={(d) => d.length === 0} emptyTitle="No connections in this range" emptyHint="Per-connection detail needs full capture (Diagnostics).">
        {(rows) => <Chart rows={rows} range={range} />}
      </StateView>
    </section>
  );
}

function Chart({ rows, range }: { rows: SpanRow[]; range: Range }) {
  const [wrap, measured] = useWidth<HTMLDivElement>();
  const [top, setTop] = useState(0);
  const [picked, setPicked] = useState<SpanRow | null>(null);
  // Drawn at the real pixel width, so nothing (especially text) is ever stretched.
  const W = Math.max(320, measured || 320);
  const labelW = Math.round(Math.min(260, Math.max(150, W * 0.3)));
  const plotW = Math.max(120, W - labelW - 12);
  const maxChars = Math.max(10, Math.floor((labelW - 34) / 6.4));
  const { start, end } = visibleWindow(top, VIEW_H, ROW, rows.length);
  const span = Math.max(1, range.to - range.from);
  const x = (ts: number) => labelW + ((Math.min(Math.max(ts, range.from), range.to) - range.from) / span) * plotW;
  const maxBytes = useMemo(() => Math.max(1, ...rows.map((r) => r.tx + r.rx)), [rows]);
  const bodyH = Math.min(VIEW_H, rows.length * ROW);

  return (
    <div className="wf" ref={wrap}>
      <svg width={W} height={AXIS_H} viewBox={`0 0 ${W} ${AXIS_H}`} className="wf-axis" role="img" aria-label={`Time axis from ${formatTime(range.from, 'minute')} to ${formatTime(range.to, 'minute')}`}>
        {[0, 0.25, 0.5, 0.75, 1].map((f) => (
          <text key={f} x={labelW + f * plotW} y={17} textAnchor={f === 1 ? 'end' : f === 0 ? 'start' : 'middle'} className="axis-label">
            {formatTime(range.from + f * span, span > 2 * 86_400 ? 'day' : 'minute')}
          </text>
        ))}
      </svg>
      <div className="wf-body" style={{ height: bodyH }} onScroll={(e) => setTop(e.currentTarget.scrollTop)} tabIndex={0} role="region" aria-label="Connections, scrollable">
        <svg width={W - 8} height={rows.length * ROW} viewBox={`0 0 ${W - 8} ${rows.length * ROW}`}>
          {rows.slice(start, end).map((r, i) => {
            const y = (start + i) * ROW;
            const x1 = x(r.start_ts);
            const w = Math.max(4, x(r.end_ts) - x1);
            const weight = 0.45 + 0.55 * ((r.tx + r.rx) / maxBytes);
            return (
              <g key={r.flow_id} onClick={() => setPicked(r)} className="wf-row">
                <title>{`${r.app_name} → ${r.remote_ip}:${r.remote_port} · ${formatBytes(r.tx + r.rx)} · ${formatDuration(r.end_ts - r.start_ts)}`}</title>
                <rect x={0} y={y} width={W} height={ROW} className={`wf-hit ${(start + i) % 2 ? 'wf-stripe' : 'wf-plain'}`} />
                <circle cx={14} cy={y + ROW / 2} r={4} fill={colorFor(r.app_name)} />
                <text x={26} y={y + ROW / 2 + 4} className="wf-label">{truncate(`${r.app_name} · ${r.remote_ip}`, maxChars)}</text>
                <rect x={x1} y={y + 7} width={w} height={ROW - 14} rx={4} fill={colorFor(r.app_name)} opacity={weight} className="wf-bar" style={{ animationDelay: `${Math.min(i * 14, 280)}ms` }} />
              </g>
            );
          })}
        </svg>
      </div>
      <p className="hint" role="status">
        {rows.length} connections.{' '}
        {picked ? `${picked.app_name} → ${picked.remote_ip}:${picked.remote_port} (${protoName(picked.proto)}): sent ${formatBytes(picked.tx)}, received ${formatBytes(picked.rx)}, active ${formatDuration(picked.end_ts - picked.start_ts)}.` : 'Select a bar for details.'}
      </p>
    </div>
  );
}
