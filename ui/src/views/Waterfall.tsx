import { useMemo, useRef, useState } from 'react';
import { StateView } from '../components/StateView.tsx';
import { formatBytes, formatDuration, formatTime, protoName, visibleWindow } from '../format.ts';
import { useAsync } from '../hooks.ts';
import { ipc } from '../ipc.ts';
import type { Range, SpanRow } from '../types.ts';

const ROW = 24;
const VIEW_H = 420;
const LABEL_W = 220;
const PLOT_W = 760;
const PALETTE = ['#3dd6c3', '#ffb020', '#7cc4ff', '#ff7a90', '#b79cff', '#9be564', '#ffd166', '#5ec2ff'];

function colorFor(appId: number): string {
  return PALETTE[appId % PALETTE.length] ?? '#3dd6c3';
}

export function Waterfall({ range }: { range: Range }) {
  const [appId, setAppId] = useState<number | undefined>(undefined);
  const [apps] = useAsync(() => ipc.usageByApp(range, undefined, 50), [range.from, range.to]);
  const [spans, reload] = useAsync(() => ipc.spans(range, appId), [range.from, range.to, appId]);

  return (
    <section aria-labelledby="wf-h">
      <h2 id="wf-h">Connection waterfall</h2>
      <p className="hint">Each bar is one connection: when it started, how long it was active and how much it moved. Earliest first.</p>
      <label className="field inline">
        <span>App</span>
        <select value={appId ?? ''} onChange={(e) => setAppId(e.target.value ? Number(e.target.value) : undefined)}>
          <option value="">All apps</option>
          {(apps.data ?? []).map((a) => <option key={a.app_id} value={a.app_id}>{a.name}</option>)}
        </select>
      </label>
      <StateView result={spans} onRetry={reload} isEmpty={(d) => d.length === 0} emptyTitle="No connections in this range" emptyHint="Per-connection detail needs full capture (Diagnostics).">
        {(rows) => <Chart rows={rows} range={range} />}
      </StateView>
    </section>
  );
}

function Chart({ rows, range }: { rows: SpanRow[]; range: Range }) {
  const [top, setTop] = useState(0);
  const [picked, setPicked] = useState<SpanRow | null>(null);
  const box = useRef<HTMLDivElement>(null);
  const { start, end } = visibleWindow(top, VIEW_H, ROW, rows.length);
  const span = Math.max(1, range.to - range.from);
  const x = (ts: number) => LABEL_W + ((Math.min(Math.max(ts, range.from), range.to) - range.from) / span) * PLOT_W;
  const maxBytes = useMemo(() => Math.max(1, ...rows.map((r) => r.tx + r.rx)), [rows]);

  return (
    <div className="wf">
      <svg viewBox={`0 0 ${LABEL_W + PLOT_W} 22`} className="wf-axis" role="img" aria-label={`Time axis from ${formatTime(range.from, 'minute')} to ${formatTime(range.to, 'minute')}`} preserveAspectRatio="none">
        {[0, 0.25, 0.5, 0.75, 1].map((f) => (
          <text key={f} x={LABEL_W + f * PLOT_W} y={15} textAnchor={f === 1 ? 'end' : f === 0 ? 'start' : 'middle'} className="axis-label">
            {formatTime(range.from + f * span, span > 2 * 86_400 ? 'day' : 'minute')}
          </text>
        ))}
      </svg>
      <div ref={box} className="wf-body" style={{ height: Math.min(VIEW_H, rows.length * ROW) }} onScroll={(e) => setTop(e.currentTarget.scrollTop)} tabIndex={0} role="region" aria-label="Connections, scrollable">
        <svg viewBox={`0 0 ${LABEL_W + PLOT_W} ${rows.length * ROW}`} width="100%" height={rows.length * ROW} preserveAspectRatio="none">
          {rows.slice(start, end).map((r, i) => {
            const y = (start + i) * ROW;
            const x1 = x(r.start_ts);
            const w = Math.max(3, x(r.end_ts) - x1);
            const weight = 0.35 + 0.65 * ((r.tx + r.rx) / maxBytes);
            return (
              <g key={r.flow_id} onClick={() => setPicked(r)} className="wf-row">
                <title>{`${r.app_name} → ${r.remote_ip}:${r.remote_port} · ${formatBytes(r.tx + r.rx)} · ${formatDuration(r.end_ts - r.start_ts)}`}</title>
                <rect x={0} y={y} width={LABEL_W + PLOT_W} height={ROW} className={(start + i) % 2 ? 'wf-stripe' : 'wf-plain'} />
                <text x={6} y={y + 16} className="wf-label">{r.app_name} · {r.remote_ip}</text>
                <rect x={x1} y={y + 5} width={w} height={ROW - 10} rx={3} fill={colorFor(r.app_id)} opacity={weight} />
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
