import { useCallback, useEffect, useMemo, useState } from 'react';
import { ErrorBoundary } from './components/ErrorBoundary.tsx';
import { Icon, type IconName } from './components/Icon.tsx';
import { Segmented } from './components/Segmented.tsx';
import { rangeFor, type RangeKey } from './format.ts';
import { useAsync } from './hooks.ts';
import { ipc } from './ipc.ts';
import { Budget } from './views/Budget.tsx';
import { Diagnostics } from './views/Diagnostics.tsx';
import { Live } from './views/Live.tsx';
import { Settings } from './views/Settings.tsx';
import { Usage } from './views/Usage.tsx';
import { Waterfall } from './views/Waterfall.tsx';

type Tab = 'live' | 'usage' | 'waterfall' | 'budget' | 'settings' | 'diagnostics';
const NAV: { id: Tab; label: string; title: string; icon: IconName }[] = [
  { id: 'live', label: 'Live', title: 'Live', icon: 'bolt' },
  { id: 'usage', label: 'Usage', title: 'Usage', icon: 'usage' },
  { id: 'waterfall', label: 'Connections', title: 'Connections', icon: 'waterfall' },
  { id: 'budget', label: 'Data cap', title: 'Data cap', icon: 'cap' },
  { id: 'settings', label: 'Settings', title: 'Settings', icon: 'settings' },
  { id: 'diagnostics', label: 'Diagnostics', title: 'Diagnostics', icon: 'pulse' },
];
const RANGES = ['1h', '24h', '7d', '30d'] as const satisfies readonly RangeKey[];
const nowSec = () => Math.floor(Date.now() / 1000);

export function App() {
  const [tab, setTab] = useState<Tab>('live');
  const [seenNotice, setSeenNotice] = useState<string | null>(null);
  const [rangeKey, setRangeKey] = useState<RangeKey>('24h');
  const [networkId, setNetworkId] = useState<number | undefined>(undefined);
  const [now, setNow] = useState(nowSec());
  const [spin, setSpin] = useState(false);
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
  const refresh = useCallback(() => {
    setNow(nowSec());
    reloadStatus();
    setSpin(true);
    window.setTimeout(() => setSpin(false), 800);
  }, [reloadStatus]);

  const s = status.data;
  const current = NAV.find((n) => n.id === tab) ?? NAV[0]!;
  const showFilters = tab === 'usage' || tab === 'waterfall' || tab === 'settings';
  const networkName = (nets.data ?? []).find((n) => n.network_id === networkId)?.name;

  return (
    <div className="app">
      <a className="skip" href="#main">Skip to content</a>
      <aside className="rail">
        <div className="brand"><img src="logo.svg" alt="" /><span>Hawkbyte</span></div>
        <nav className="nav" aria-label="Sections" style={{ ['--i' as string]: NAV.findIndex((n) => n.id === tab), ['--n' as string]: NAV.length }}>
          {NAV.map((n) => (
            <button key={n.id} type="button" className="nav-item" aria-current={tab === n.id ? 'page' : undefined} onClick={() => setTab(n.id)} title={n.label}>
              <Icon name={n.icon} />
              <span className="nav-label">{n.label}</span>
            </button>
          ))}
        </nav>
        <div className="rail-foot">
          <button type="button" className="status" onClick={() => setTab('diagnostics')} aria-label="Capture status and network. Open diagnostics">
            <span className="status-line">
              <span className={s?.capture === 'running' ? 'dot on' : 'dot'} />
              <span className="status-text">{s ? (s.capture === 'running' ? 'Full capture on' : 'Totals only') : 'Checking…'}</span>
            </span>
            <span className="status-line">
              <Icon name="wifi" size={14} />
              <span className="status-text">{s ? (s.network ? s.network.name : 'Offline') : '…'}</span>
              {s?.network?.metered && <span className="tag status-text">metered</span>}
            </span>
          </button>
        </div>
      </aside>

      <p className="watermark">Rajesh Kumar G &middot; rajeshkumarg.com &middot; github.com/Rajeshkumarg-14</p>

      <div className="stage">
        <header className="bar">
          <img className="bar-logo" src="logo.svg" alt="" />
          <h1>{current.title}</h1>
          <button type="button" className="status-mini" onClick={() => setTab('diagnostics')} aria-label="Capture status and network. Open diagnostics">
            <span className={s?.capture === 'running' ? 'dot on' : 'dot'} />
            <span>{s ? (s.network ? s.network.name : 'Offline') : '…'}</span>
          </button>
          {showFilters && (
            <div className="filters" role="group" aria-label="Filters">
              <Segmented label="Time range" name="range" options={RANGES} value={rangeKey} onChange={setRangeKey} />
              {tab === 'usage' && (
                <label className="field inline">
                  <span>Network</span>
                  <select value={networkId ?? ''} onChange={(e) => setNetworkId(e.target.value ? Number(e.target.value) : undefined)}>
                    <option value="">All networks</option>
                    {(nets.data ?? []).map((n) => <option key={n.network_id} value={n.network_id}>{n.name}</option>)}
                  </select>
                </label>
              )}
              <button type="button" className={spin ? 'icon-btn spinning' : 'icon-btn'} onClick={refresh} aria-label="Refresh" title="Refresh">
                <Icon name="refresh" size={18} />
              </button>
            </div>
          )}
        </header>

        <main id="main" tabIndex={-1}>
          {s && !s.storage_ok && (
            <div className="banner warn" role="alert">
              <Icon name="alert" size={18} />
              <p>Hawkbyte could not save to its database just now (the disk may be full or busy). Your recent usage is held in memory and will be saved as soon as it works again.</p>
            </div>
          )}
          {s?.notice && s.notice !== seenNotice && (
            <div className="banner info" role="status">
              <Icon name="alert" size={18} />
              <p>{s.notice}</p>
              <button type="button" className="linklike" onClick={() => setSeenNotice(s.notice)}>Dismiss</button>
            </div>
          )}
          <div key={tab} className="view" data-dir="tab">
            <ErrorBoundary key={tab}>
              {tab === 'live' && <Live onGoto={setTab} />}
              {tab === 'usage' && <Usage range={range} rangeKey={rangeKey} networkId={networkId} networkName={networkName} onPickNetwork={setNetworkId} />}
              {tab === 'waterfall' && <Waterfall range={range} />}
              {tab === 'budget' && <Budget />}
              {tab === 'settings' && <Settings range={range} />}
              {tab === 'diagnostics' && <Diagnostics onChanged={refresh} />}
            </ErrorBoundary>
          </div>
        </main>
      </div>
    </div>
  );
}
