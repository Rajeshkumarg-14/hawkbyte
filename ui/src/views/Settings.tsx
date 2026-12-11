import { useState } from 'react';
import { StateView } from '../components/StateView.tsx';
import { useAsync } from '../hooks.ts';
import { ipc } from '../ipc.ts';
import type { Range } from '../types.ts';

export function Settings({ range }: { range: Range }) {
  const [s, reload] = useAsync(() => ipc.settings(), []);
  const [busy, setBusy] = useState(false);
  const [msg, setMsg] = useState<string | null>(null);
  const [err, setErr] = useState<string | null>(null);

  async function toggle(enabled: boolean) {
    setBusy(true); setErr(null);
    try { await ipc.setStartWithWindows(enabled); reload(); } catch (e) { setErr(e instanceof Error ? e.message : 'Could not change the setting.'); } finally { setBusy(false); }
  }

  async function doExport(kind: 'csv' | 'json') {
    setErr(null); setMsg(null);
    try { setMsg(`Saved to ${await ipc.exportData(kind, range)}`); } catch (e) { setErr(e instanceof Error ? e.message : 'Export failed.'); }
  }

  return (
    <section aria-label="Settings" className="panel" style={{ padding: '0 var(--s-5)' }}>
      {err && <p className="danger toast" role="alert" style={{ paddingTop: 'var(--s-4)' }}>{err}</p>}
      <StateView result={s} onRetry={reload} skeleton="block">
        {(v) => (
          <>
            <div className="section">
              <div className="switch-row">
                <div>
                  <h3 id="sw-l">Start with Windows</h3>
                  <p id="sw-d" className="hint">Starts quietly in the system tray at sign-in with no window open, so it uses very little memory and CPU. It waits about 45 seconds after sign-in and samples gently while hidden.</p>
                </div>
                <button type="button" role="switch" aria-checked={v.start_with_windows} aria-labelledby="sw-l" aria-describedby="sw-d" className="switch" disabled={busy} onClick={() => toggle(!v.start_with_windows)}><i /></button>
              </div>
              {v.start_with_windows && !v.start_effective && (
                <p className="danger toast" role="alert">Windows has this turned off in Settings &gt; Apps &gt; Startup (or Task Manager). Turn it on there for Hawkbyte to start at sign-in.</p>
              )}
              <p className="hint">At sign-in Hawkbyte tracks adapter totals and your data cap without admin rights. Per-app detail starts after you click “Start full capture” (one administrator prompt).</p>
            </div>

            <div className="section">
              <h3>History</h3>
              <p className="hint">Minute detail is kept for {v.minute_days} days and hourly totals for {v.hour_days} days. Daily totals are kept forever.</p>
            </div>

            <div className="section">
              <h3>Export</h3>
              <p className="hint">Saves the current time range as a file in your Downloads folder.</p>
              <div className="row">
                <button type="button" className="btn" onClick={() => doExport('csv')}>Export CSV</button>
                <button type="button" className="btn" onClick={() => doExport('json')}>Export JSON</button>
              </div>
              {msg && <p role="status" className="ok toast" style={{ marginTop: 'var(--s-3)' }}>{msg}</p>}
            </div>

            <div className="section">
              <h3>Remote host owners</h3>
              <p className="hint">{v.geo_rows > 0 ? `${v.geo_rows.toLocaleString()} address ranges loaded.` : 'Optional: place an ip2asn-combined.tsv file in the Hawkbyte data folder to show who owns each remote address. Hawkbyte never downloads it for you.'}</p>
            </div>
          </>
        )}
      </StateView>
    </section>
  );
}
