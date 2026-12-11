import { useMemo, useState } from 'react';
import { StateView } from '../components/StateView.tsx';
import { Timeline } from '../components/Timeline.tsx';
import { VirtualTable, type Column } from '../components/VirtualTable.tsx';
import { bucketFor, formatBytes, formatTime, percentOf, protoName, type RangeKey } from '../format.ts';
import { useAsync } from '../hooks.ts';
import { ipc } from '../ipc.ts';
import type { AppNetworkUsage, AppUsage, FlowRow, NetworkUsage, Range } from '../types.ts';

interface Props {
  range: Range;
  rangeKey: RangeKey;
  networkId: number | undefined;
  onPickNetwork: (id: number | undefined) => void;
}

type Level =
  | { kind: 'root' }
  | { kind: 'app'; app: AppUsage }
  | { kind: 'flow'; app: AppUsage; flow: FlowRow };

const total = (r: { tx: number; rx: number }) => r.tx + r.rx;

function Kpi({ label, value, hint }: { label: string; value: string; hint?: string }) {
  return (
    <div className="kpi">
      <dt>{label}</dt>
      <dd>{value}</dd>
      {hint && <small>{hint}</small>}
    </div>
  );
}

export function Usage({ range, rangeKey, networkId, onPickNetwork }: Props) {
  const [stack, setStack] = useState<Level[]>([{ kind: 'root' }]);
  const level = stack[stack.length - 1] ?? { kind: 'root' as const };
  const bucket = bucketFor(rangeKey);
  const push = (l: Level) => setStack((s) => [...s, l]);
  const popTo = (i: number) => setStack((s) => s.slice(0, i + 1));

  const crumbs = stack.map((l, i) => {
    const label = l.kind === 'root' ? 'All usage' : l.kind === 'app' ? l.app.name : `${l.flow.remote_ip}:${l.flow.remote_port}`;
    const last = i === stack.length - 1;
    return (
      <li key={i}>
        {last ? <span aria-current="page">{label}</span> : <button type="button" className="linklike" onClick={() => popTo(i)}>{label}</button>}
      </li>
    );
  });

  return (
    <section aria-labelledby="usage-h">
      <h2 id="usage-h" className="sr-only">Usage</h2>
      <nav aria-label="Drilldown" className="crumbs"><ol>{crumbs}</ol></nav>
      {level.kind === 'root' && <Root range={range} bucket={bucket} networkId={networkId} onPickNetwork={onPickNetwork} onOpenApp={(app) => push({ kind: 'app', app })} />}
      {level.kind === 'app' && <AppLevel app={level.app} range={range} bucket={bucket} networkId={networkId} onOpenFlow={(flow) => push({ kind: 'flow', app: level.app, flow })} />}
      {level.kind === 'flow' && <FlowLevel flow={level.flow} range={range} />}
    </section>
  );
}

function Root({ range, bucket, networkId, onPickNetwork, onOpenApp }: { range: Range; bucket: 'hour' | 'day'; networkId: number | undefined; onPickNetwork: (id: number | undefined) => void; onOpenApp: (a: AppUsage) => void }) {
  const [view, setView] = useState<'apps' | 'networks' | 'matrix'>('apps');
  const [apps, reloadApps] = useAsync(() => ipc.usageByApp(range, networkId), [range.from, range.to, networkId]);
  const [nets, reloadNets] = useAsync(() => ipc.usageByNetwork(range), [range.from, range.to]);
  const [line, reloadLine] = useAsync(() => ipc.timeline(range, bucket, undefined, networkId), [range.from, range.to, bucket, networkId]);
  const [matrix, reloadMatrix] = useAsync(() => ipc.matrix(range), [range.from, range.to]);

  const sums = useMemo(() => {
    const rows = apps.data ?? [];
    return { tx: rows.reduce((s, r) => s + r.tx, 0), rx: rows.reduce((s, r) => s + r.rx, 0), n: rows.length };
  }, [apps.data]);

  const appCols: Column<AppUsage>[] = [
    { key: 'name', header: 'App', width: 'minmax(120px,2fr)', render: (r) => <span title={r.path}>{r.name}</span> },
    { key: 'share', header: 'Share', width: '90px', render: (r) => <span className="share"><span className="track"><i style={{ width: `${percentOf(total(r), sums.tx + sums.rx)}%` }} /></span>{percentOf(total(r), sums.tx + sums.rx)}%</span> },
    { key: 'tx', header: 'Sent', width: '90px', numeric: true, render: (r) => formatBytes(r.tx) },
    { key: 'rx', header: 'Received', width: '100px', numeric: true, render: (r) => formatBytes(r.rx) },
    { key: 'tot', header: 'Total', width: '100px', numeric: true, render: (r) => <strong>{formatBytes(total(r))}</strong> },
  ];
  const netCols: Column<NetworkUsage>[] = [
    { key: 'name', header: 'Wi-Fi / network', width: 'minmax(120px,2fr)', render: (r) => <>{r.name} <small className="muted">{r.kind}</small></> },
    { key: 'apps', header: 'Apps', width: '60px', numeric: true, render: (r) => r.apps },
    { key: 'tx', header: 'Sent', width: '90px', numeric: true, render: (r) => formatBytes(r.tx) },
    { key: 'rx', header: 'Received', width: '100px', numeric: true, render: (r) => formatBytes(r.rx) },
    { key: 'tot', header: 'Total', width: '100px', numeric: true, render: (r) => <strong>{formatBytes(total(r))}</strong> },
  ];
  const matCols: Column<AppNetworkUsage>[] = [
    { key: 'app', header: 'App', width: 'minmax(110px,1.5fr)', render: (r) => r.app_name },
    { key: 'net', header: 'Used on', width: 'minmax(110px,1.5fr)', render: (r) => r.network_name },
    { key: 'tx', header: 'Sent', width: '90px', numeric: true, render: (r) => formatBytes(r.tx) },
    { key: 'rx', header: 'Received', width: '100px', numeric: true, render: (r) => formatBytes(r.rx) },
    { key: 'tot', header: 'Total', width: '100px', numeric: true, render: (r) => <strong>{formatBytes(total(r))}</strong> },
  ];

  return (
    <>
      <dl className="kpis">
        <Kpi label="Total used" value={formatBytes(sums.tx + sums.rx)} hint={networkId ? 'on the selected network' : 'all networks'} />
        <Kpi label="Received" value={formatBytes(sums.rx)} />
        <Kpi label="Sent" value={formatBytes(sums.tx)} />
        <Kpi label="Apps" value={String(sums.n)} />
      </dl>

      <StateView result={line} onRetry={reloadLine} isEmpty={(d) => d.length === 0} emptyTitle="No traffic recorded in this range" emptyHint="Try a longer range, or start full capture in Diagnostics to see per-app bytes.">
        {(points) => <Timeline points={points} bucket={bucket} title={networkId ? 'Usage on the selected network' : 'Usage over time'} />}
      </StateView>

      <div className="tabs" role="tablist" aria-label="Breakdown">
        {([['apps', 'By app'], ['networks', 'By Wi-Fi'], ['matrix', 'App × Wi-Fi']] as const).map(([k, label]) => (
          <button key={k} type="button" role="tab" id={`tab-${k}`} aria-selected={view === k} aria-controls="breakdown" className="tab" onClick={() => setView(k)}>{label}</button>
        ))}
      </div>
      <div id="breakdown" role="tabpanel" aria-labelledby={`tab-${view}`}>
        {view === 'apps' && (
          <StateView result={apps} onRetry={reloadApps} isEmpty={(d) => d.length === 0}>
            {(rows) => <VirtualTable label="Usage by app" rows={rows} columns={appCols} rowKey={(r) => r.app_id} onOpen={onOpenApp} openLabel={(r) => `Open ${r.name}`} />}
          </StateView>
        )}
        {view === 'networks' && (
          <StateView result={nets} onRetry={reloadNets} isEmpty={(d) => d.length === 0}>
            {(rows) => (
              <>
                <VirtualTable label="Usage by Wi-Fi" rows={rows} columns={netCols} rowKey={(r) => r.network_id} onOpen={(r) => { onPickNetwork(networkId === r.network_id ? undefined : r.network_id); setView('apps'); }} openLabel={(r) => `Show apps on ${r.name}`} />
                <p className="hint">Select a network to see only the apps that used it.</p>
              </>
            )}
          </StateView>
        )}
        {view === 'matrix' && (
          <StateView result={matrix} onRetry={reloadMatrix} isEmpty={(d) => d.length === 0}>
            {(rows) => <VirtualTable label="Which app used which Wi-Fi" rows={rows} columns={matCols} rowKey={(r) => `${r.app_id}-${r.network_id}`} />}
          </StateView>
        )}
      </div>
    </>
  );
}

function AppLevel({ app, range, bucket, networkId, onOpenFlow }: { app: AppUsage; range: Range; bucket: 'hour' | 'day'; networkId: number | undefined; onOpenFlow: (f: FlowRow) => void }) {
  const [line, reloadLine] = useAsync(() => ipc.timeline(range, bucket, app.app_id, networkId), [range.from, range.to, bucket, app.app_id, networkId]);
  const [flows, reloadFlows] = useAsync(() => ipc.flows(app.app_id, range), [range.from, range.to, app.app_id]);
  const [matrix] = useAsync(() => ipc.matrix(range), [range.from, range.to]);
  const perNet = (matrix.data ?? []).filter((m) => m.app_id === app.app_id);

  const cols: Column<FlowRow>[] = [
    { key: 'host', header: 'Remote host', width: 'minmax(140px,2fr)', render: (r) => <span>{r.remote_ip}:{r.remote_port} <small className="muted">{protoName(r.proto)}</small></span> },
    { key: 'org', header: 'Owner', width: 'minmax(100px,1.5fr)', render: (r) => (r.org ? `${r.org}${r.country ? ` · ${r.country}` : ''}` : <span className="muted">unknown (no geo file)</span>) },
    { key: 'last', header: 'Last seen', width: '90px', render: (r) => formatTime(r.last_ts, 'minute') },
    { key: 'tx', header: 'Sent', width: '80px', numeric: true, render: (r) => formatBytes(r.tx) },
    { key: 'rx', header: 'Received', width: '90px', numeric: true, render: (r) => formatBytes(r.rx) },
  ];

  return (
    <>
      <h3 className="level-title">{app.name} <small className="muted">{app.path}</small></h3>
      <dl className="kpis">
        <Kpi label="Total" value={formatBytes(total(app))} />
        <Kpi label="Received" value={formatBytes(app.rx)} />
        <Kpi label="Sent" value={formatBytes(app.tx)} />
      </dl>
      {perNet.length > 0 && (
        <p className="chips" aria-label="Used on these networks">
          {perNet.map((m) => <span key={m.network_id} className="chip">{m.network_name}: {formatBytes(total(m))}</span>)}
        </p>
      )}
      <StateView result={line} onRetry={reloadLine} isEmpty={(d) => d.length === 0}>
        {(points) => <Timeline points={points} bucket={bucket} title={`${app.name} over time`} />}
      </StateView>
      <StateView result={flows} onRetry={reloadFlows} isEmpty={(d) => d.length === 0} emptyTitle="No remote hosts recorded" emptyHint="Per-host detail needs full capture (Diagnostics).">
        {(rows) => <VirtualTable label={`Remote hosts for ${app.name}`} rows={rows} columns={cols} rowKey={(r) => r.flow_id} onOpen={onOpenFlow} openLabel={(r) => `Open ${r.remote_ip}`} />}
      </StateView>
    </>
  );
}

function FlowLevel({ flow, range }: { flow: FlowRow; range: Range }) {
  const [pts, reload] = useAsync(() => ipc.flowSamples(flow.flow_id, range), [flow.flow_id, range.from, range.to]);
  return (
    <>
      <h3 className="level-title">{flow.remote_ip}:{flow.remote_port} <small className="muted">{protoName(flow.proto)}{flow.org ? ` · ${flow.org}` : ''}</small></h3>
      <dl className="kpis">
        <Kpi label="Received" value={formatBytes(flow.rx)} />
        <Kpi label="Sent" value={formatBytes(flow.tx)} />
        <Kpi label="First seen" value={formatTime(flow.first_ts, 'minute')} />
        <Kpi label="Last seen" value={formatTime(flow.last_ts, 'minute')} />
      </dl>
      <StateView result={pts} onRetry={reload} isEmpty={(d) => d.length === 0} emptyTitle="No per-minute samples" emptyHint="Minute detail is kept for 14 days by default.">
        {(points) => <Timeline points={points} bucket="minute" title="Per-minute traffic" />}
      </StateView>
    </>
  );
}
