import { useCallback, useEffect, useMemo, useState } from 'react';
import { rangeFor, type RangeKey } from './format.ts';
import { useAsync } from './hooks.ts';
import { ipc } from './ipc.ts';
import { Budget } from './views/Budget.tsx';
import { Diagnostics } from './views/Diagnostics.tsx';
import { Settings } from './views/Settings.tsx';
import { Usage } from './views/Usage.tsx';
import { Waterfall } from './views/Waterfall.tsx';

type Tab = 'usage' | 'waterfall' | 'budget' | 'settings' | 'diagnostics';
const TABS: [Tab, string][] = [
  ['usage', 'Usage'],
  ['waterfall', 'Waterfall'],
  ['budget', 'Data cap'],
  ['settings', 'Settings'],
  ['diagnostics', 'Diagnostics'],
];
const RANGES: RangeKey[] = ['1h', '24h', '7d', '30d'];
const nowSec = () => Math.floor(Date.now() / 1000);

export function App() {
  const [tab, setTab] = useState<Tab>('usage');
  const [rangeKey, setRangeKey] = useState<RangeKey>('24h');
  const [networkId, setNetworkId] = useState<number | undefined>(undefined);
  const [now, setNow] = useState(nowSec());
  const [status, reloadStatus] = useAsync(() => ipc.status(), []);
  const [nets] = useAsync(() => ipc.networks(), []);

  // Refresh only when the window becomes visible again: no timers while hidden.
  useEffect(() => {
    const onVisible = () => {
      if (document.visibilityState === 'visible') { setNow(nowSec()); reloadStatus(); }
    };
    document.addEventListener('visibilitychange', onVisible);
    return () => document.removeEventListener('visibilitychange', onVisible);
  }, [reloadStatus]);

  const range = useMemo(() => rangeFor(rangeKey, now), [rangeKey, now]);
  const refresh = useCallback(() => { setNow(nowSec()); reloadStatus(); }, [reloadStatus]);
  const s = status.data;

  return (
    <>
      <a className="skip" href="#main">Skip to content</a>
      <header className="top">
        <div className="brand"><img src="logo.svg" alt="" width="26" height="26" /><span>Hawkbyte</span></div>
        <nav aria-label="Sections" className="nav">
          {TABS.map(([k, label]) => (
            <button key={k} type="button" className="nav-btn" aria-current={tab === k ? 'page' : undefined} onClick={() => setTab(k)}>{label}</button>
          ))}
        </nav>
        <p className="chip-row" role="status" aria-live="polite">
          {s ? (
            <>
              <span className={`pill ${s.capture === 'running' ? 'on' : ''}`}>{s.capture === 'running' ? 'Full capture on' : 'Totals only'}</span>
              <span className="pill">{s.network ? `${s.network.name}${s.network.metered ? ' · metered' : ''}` : 'Offline'}</span>
            </>
          ) : <span className="pill">…</span>}
        </p>
      </header>

      {(tab === 'usage' || tab === 'waterfall' || tab === 'settings') && (
        <div className="toolbar" role="group" aria-label="Filters">
          <div className="seg" role="radiogroup" aria-label="Time range">
            {RANGES.map((k) => (
              <label key={k} className={rangeKey === k ? 'seg-on' : undefined}>
                <input type="radio" name="range" value={k} checked={rangeKey === k} onChange={() => setRangeKey(k)} />
                <span>{k}</span>
              </label>
            ))}
          </div>
          {tab === 'usage' && (
            <label className="field inline">
              <span>Network</span>
              <select value={networkId ?? ''} onChange={(e) => setNetworkId(e.target.value ? Number(e.target.value) : undefined)}>
                <option value="">All networks</option>
                {(nets.data ?? []).map((n) => <option key={n.network_id} value={n.network_id}>{n.name}</option>)}
              </select>
            </label>
          )}
          <button type="button" className="btn" onClick={refresh}>Refresh</button>
        </div>
      )}

      <main id="main" tabIndex={-1}>
        {tab === 'usage' && <Usage range={range} rangeKey={rangeKey} networkId={networkId} onPickNetwork={setNetworkId} />}
        {tab === 'waterfall' && <Waterfall range={range} />}
        {tab === 'budget' && <Budget />}
        {tab === 'settings' && <Settings range={range} />}
        {tab === 'diagnostics' && <Diagnostics onChanged={refresh} />}
      </main>
    </>
  );
}
