import { useMemo, useState } from 'react';
import { Avatar } from '../components/Avatar.tsx';
import { Icon } from '../components/Icon.tsx';
import { StateView } from '../components/StateView.tsx';
import { Tabs } from '../components/Tabs.tsx';
import { Timeline } from '../components/Timeline.tsx';
import { VirtualTable, type Column } from '../components/VirtualTable.tsx';
import { bucketFor, formatBytes, formatTime, percentOf, protoName, rangePhrase, type RangeKey } from '../format.ts';
import { useAsync } from '../hooks.ts';
import { ipc } from '../ipc.ts';
import type { AppNetworkUsage, AppUsage, FlowRow, NetworkUsage, Range } from '../types.ts';

interface Props {
  range: Range;
  rangeKey: RangeKey;
  networkId: number | undefined;
  networkName: string | undefined;
  onPickNetwork: (id: number | undefined) => void;
}

type Level =
  | { kind: 'root' }
  | { kind: 'app'; app: AppUsage }
  | { kind: 'flow'; app: AppUsage; flow: FlowRow };

type Dir = 'fwd' | 'back';
type BreakdownView = 'apps' | 'networks' | 'matrix';
const BREAKDOWN_TABS = [
  { id: 'apps', label: 'By app' },
  { id: 'networks', label: 'By Wi-Fi' },
  { id: 'matrix', label: 'App × Wi-Fi' },
] as const;

const total = (r: { tx: number; rx: number }) => r.tx + r.rx;

export function Usage({ range, rangeKey, networkId, networkName, onPickNetwork }: Props) {
  const [stack, setStack] = useState<Level[]>([{ kind: 'root' }]);
  const [dir, setDir] = useState<Dir>('fwd');
  const level = stack[stack.length - 1] ?? { kind: 'root' as const };
  const bucket = bucketFor(rangeKey);
  const push = (l: Level) => { setDir('fwd'); setStack((s) => [...s, l]); };
  const popTo = (i: number) => { setDir('back'); setStack((s) => s.slice(0, i + 1)); };
  const back = () => popTo(Math.max(0, stack.length - 2));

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
    <section aria-label="Usage">
      {stack.length > 1 && <nav aria-label="Drilldown" className="crumbs"><ol>{crumbs}</ol></nav>}
      <div key={stack.length} className="view" data-dir={dir}>
        {level.kind === 'root' && <Root range={range} rangeKey={rangeKey} bucket={bucket} networkId={networkId} networkName={networkName} onPickNetwork={onPickNetwork} onOpenApp={(app) => push({ kind: 'app', app })} />}
        {level.kind === 'app' && <AppLevel app={level.app} range={range} bucket={bucket} networkId={networkId} onBack={back} onOpenFlow={(flow) => push({ kind: 'flow', app: level.app, flow })} />}
        {level.kind === 'flow' && <FlowLevel flow={level.flow} range={range} onBack={back} />}
      </div>
    </section>
  );
}

function Root({ range, rangeKey, bucket, networkId, networkName, onPickNetwork, onOpenApp }: { range: Range; rangeKey: RangeKey; bucket: 'hour' | 'day'; networkId: number | undefined; networkName: string | undefined; onPickNetwork: (id: number | undefined) => void; onOpenApp: (a: AppUsage) => void }) {
  const [view, setView] = useState<BreakdownView>('apps');
  const [apps, reloadApps] = useAsync(() => ipc.usageByApp(range, networkId), [range.from, range.to, networkId]);
  const [nets, reloadNets] = useAsync(() => ipc.usageByNetwork(range), [range.from, range.to]);
  const [line, reloadLine] = useAsync(() => ipc.timeline(range, bucket, undefined, networkId), [range.from, range.to, bucket, networkId]);
  const [matrix, reloadMatrix] = useAsync(() => ipc.matrix(range), [range.from, range.to]);

  const sum = useMemo(() => (apps.data ?? []).reduce((s, r) => s + total(r), 0), [apps.data]);

  const appCols: Column<AppUsage>[] = [
    { key: 'name', header: 'App', width: 'minmax(160px,2.4fr)', render: (r) => <span className="app-cell" title={r.path}><Avatar name={r.name} /><span>{r.name}</span></span> },
    { key: 'share', header: 'Share', width: '116px', render: (r) => <span className="share"><span className="track"><i style={{ width: `${percentOf(total(r), sum)}%` }} /></span>{percentOf(total(r), sum)}%</span> },
    { key: 'tx', header: 'Sent', width: '88px', numeric: true, render: (r) => formatBytes(r.tx) },
    { key: 'rx', header: 'Received', width: '100px', numeric: true, render: (r) => formatBytes(r.rx) },
    { key: 'tot', header: 'Total', width: '96px', numeric: true, render: (r) => <strong>{formatBytes(total(r))}</strong> },
  ];
  const netCols: Column<NetworkUsage>[] = [
    { key: 'name', header: 'Wi-Fi / network', width: 'minmax(160px,2.4fr)', render: (r) => <span className="app-cell"><Avatar name={r.name} /><span>{r.name} <small className="faint">{r.kind}</small></span></span> },
    { key: 'apps', header: 'Apps', width: '64px', numeric: true, render: (r) => r.apps },
    { key: 'tx', header: 'Sent', width: '88px', numeric: true, render: (r) => formatBytes(r.tx) },
    { key: 'rx', header: 'Received', width: '100px', numeric: true, render: (r) => formatBytes(r.rx) },
    { key: 'tot', header: 'Total', width: '96px', numeric: true, render: (r) => <strong>{formatBytes(total(r))}</strong> },
  ];
  const matCols: Column<AppNetworkUsage>[] = [
    { key: 'app', header: 'App', width: 'minmax(140px,1.6fr)', render: (r) => <span className="app-cell"><Avatar name={r.app_name} /><span>{r.app_name}</span></span> },
    { key: 'net', header: 'Used on', width: 'minmax(120px,1.4fr)', render: (r) => r.network_name },
    { key: 'tx', header: 'Sent', width: '88px', numeric: true, render: (r) => formatBytes(r.tx) },
    { key: 'rx', header: 'Received', width: '100px', numeric: true, render: (r) => formatBytes(r.rx) },
    { key: 'tot', header: 'Total', width: '96px', numeric: true, render: (r) => <strong>{formatBytes(total(r))}</strong> },
  ];

  return (
    <div className="stack">
      <StateView result={line} onRetry={reloadLine} skeleton="chart" isEmpty={(d) => d.length === 0} emptyTitle="No traffic recorded in this range" emptyHint="Try a longer range, or start full capture in Diagnostics to see per-app bytes.">
        {(points) => {
          const used = points.reduce((s, p) => s + p.tx + p.rx, 0);
          return (
            <Timeline
              points={points}
              bucket={bucket}
              label={networkName ? `Usage on ${networkName}` : 'Usage over time'}
              heading={<h2><strong>{formatBytes(used)}</strong> <span>{rangePhrase(rangeKey)}{networkName ? ` on ${networkName}` : ''}</span></h2>}
              extra={apps.data ? <span><b>{apps.data.length}</b> apps</span> : undefined}
            />
          );
        }}
      </StateView>

      <div>
        <Tabs label="Breakdown" idPrefix="bd" tabs={BREAKDOWN_TABS} value={view} onChange={setView} />
        <div id="bd-panel" role="tabpanel" aria-labelledby={`bd-${view}`}>
          {view === 'apps' && (
            <StateView result={apps} onRetry={reloadApps} skeleton="rows" isEmpty={(d) => d.length === 0}>
              {(rows) => <VirtualTable label="Usage by app" rows={rows} columns={appCols} rowKey={(r) => r.app_id} onOpen={onOpenApp} openLabel={(r) => `Open ${r.name}`} />}
            </StateView>
          )}
          {view === 'networks' && (
            <StateView result={nets} onRetry={reloadNets} skeleton="rows" isEmpty={(d) => d.length === 0}>
              {(rows) => (
                <>
                  <VirtualTable label="Usage by Wi-Fi" rows={rows} columns={netCols} rowKey={(r) => r.network_id} onOpen={(r) => { onPickNetwork(networkId === r.network_id ? undefined : r.network_id); setView('apps'); }} openLabel={(r) => `Show apps on ${r.name}`} />
                  <p className="hint">Select a network to see only the apps that used it.</p>
                </>
              )}
            </StateView>
          )}
          {view === 'matrix' && (
            <StateView result={matrix} onRetry={reloadMatrix} skeleton="rows" isEmpty={(d) => d.length === 0}>
              {(rows) => <VirtualTable label="Which app used which Wi-Fi" rows={rows} columns={matCols} rowKey={(r) => `${r.app_id}-${r.network_id}`} />}
            </StateView>
          )}
        </div>
      </div>
    </div>
  );
}

function BackButton({ onBack }: { onBack: () => void }) {
  return (
    <button type="button" className="icon-btn" onClick={onBack} aria-label="Back" title="Back">
      <Icon name="back" size={18} />
    </button>
  );
}

function AppLevel({ app, range, bucket, networkId, onBack, onOpenFlow }: { app: AppUsage; range: Range; bucket: 'hour' | 'day'; networkId: number | undefined; onBack: () => void; onOpenFlow: (f: FlowRow) => void }) {
  const [line, reloadLine] = useAsync(() => ipc.timeline(range, bucket, app.app_id, networkId), [range.from, range.to, bucket, app.app_id, networkId]);
  const [flows, reloadFlows] = useAsync(() => ipc.flows(app.app_id, range), [range.from, range.to, app.app_id]);
  const [matrix] = useAsync(() => ipc.matrix(range), [range.from, range.to]);
  const perNet = (matrix.data ?? []).filter((m) => m.app_id === app.app_id);

  const cols: Column<FlowRow>[] = [
    { key: 'host', header: 'Remote host', width: 'minmax(160px,2fr)', render: (r) => <span>{r.remote_ip}:{r.remote_port} <small className="faint">{protoName(r.proto)}</small></span> },
    { key: 'org', header: 'Owner', width: 'minmax(120px,1.5fr)', render: (r) => (r.org ? `${r.org}${r.country ? ` · ${r.country}` : ''}` : <span className="faint">unknown (no geo file)</span>) },
    { key: 'last', header: 'Last seen', width: '92px', render: (r) => formatTime(r.last_ts, 'minute') },
    { key: 'tx', header: 'Sent', width: '84px', numeric: true, render: (r) => formatBytes(r.tx) },
    { key: 'rx', header: 'Received', width: '96px', numeric: true, render: (r) => formatBytes(r.rx) },
  ];

  return (
    <div className="stack">
      <div className="drill-head">
        <BackButton onBack={onBack} />
        <Avatar name={app.name} large />
        <div><h2>{app.name}</h2><p>{app.path}</p></div>
      </div>
      {perNet.length > 0 && (
        <p className="chips" aria-label="Used on these networks">
          {perNet.map((m) => <span key={m.network_id} className="chip">{m.network_name} <b>{formatBytes(total(m))}</b></span>)}
        </p>
      )}
      <StateView result={line} onRetry={reloadLine} skeleton="chart" isEmpty={(d) => d.length === 0}>
        {(points) => (
          <Timeline points={points} bucket={bucket} label={`${app.name} over time`} heading={<h2><strong>{formatBytes(total(app))}</strong> <span>used by {app.name}</span></h2>} />
        )}
      </StateView>
      <StateView result={flows} onRetry={reloadFlows} skeleton="rows" isEmpty={(d) => d.length === 0} emptyTitle="No remote hosts recorded" emptyHint="Per-host detail needs full capture (Diagnostics).">
        {(rows) => <VirtualTable label={`Remote hosts for ${app.name}`} rows={rows} columns={cols} rowKey={(r) => r.flow_id} onOpen={onOpenFlow} openLabel={(r) => `Open ${r.remote_ip}`} />}
      </StateView>
    </div>
  );
}

function FlowLevel({ flow, range, onBack }: { flow: FlowRow; range: Range; onBack: () => void }) {
  const [pts, reload] = useAsync(() => ipc.flowSamples(flow.flow_id, range), [flow.flow_id, range.from, range.to]);
  return (
    <div className="stack">
      <div className="drill-head">
        <BackButton onBack={onBack} />
        <div>
          <h2>{flow.remote_ip}:{flow.remote_port}</h2>
          <p>{protoName(flow.proto)}{flow.org ? ` · ${flow.org}` : ''} · first seen {formatTime(flow.first_ts, 'minute')}, last seen {formatTime(flow.last_ts, 'minute')}</p>
        </div>
      </div>
      <StateView result={pts} onRetry={reload} skeleton="chart" isEmpty={(d) => d.length === 0} emptyTitle="No per-minute samples" emptyHint="Minute detail is kept for 14 days by default.">
        {(points) => (
          <Timeline points={points} bucket="minute" label="Per-minute traffic" heading={<h2><strong>{formatBytes(flow.rx + flow.tx)}</strong> <span>exchanged with this host</span></h2>} />
        )}
      </StateView>
    </div>
  );
}
