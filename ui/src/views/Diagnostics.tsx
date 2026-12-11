import { useState } from 'react';
import { StateView } from '../components/StateView.tsx';
import { useAsync } from '../hooks.ts';
import { ipc } from '../ipc.ts';
import type { CaptureState } from '../types.ts';

const CAPTURE_TEXT: Record<CaptureState, string> = {
  off: 'Off. Showing adapter totals only.',
  starting: 'Starting. Waiting for the administrator prompt.',
  running: 'Running. Per-app bytes are being recorded.',
  declined: 'The administrator prompt was declined. Nothing was started.',
  error: 'Capture stopped because of an error. Try starting it again.',
};

const WINDOWS_TOOLS: { label: string; cmd: string; why: string }[] = [
  { label: 'Adapter totals', cmd: 'Get-NetAdapterStatistics', why: 'Compare with the totals shown here (PowerShell).' },
  { label: 'Open connections by app', cmd: 'Get-NetTCPConnection -State Established | Group-Object OwningProcess', why: 'Which process owns each connection (PowerShell).' },
  { label: 'Per-app data, last 30 days', cmd: 'ms-settings:datausage', why: 'Windows’ own usage page (paste into Win+R).' },
  { label: 'Live per-process traffic', cmd: 'resmon.exe', why: 'Resource Monitor, Network tab.' },
  { label: 'ETW providers', cmd: 'logman query providers Microsoft-Windows-Kernel-Network', why: 'The event source Hawkbyte reads.' },
];

export function Diagnostics({ onChanged }: { onChanged: () => void }) {
  const [st, reload] = useAsync(() => ipc.status(), []);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const [copied, setCopied] = useState<string | null>(null);

  async function run(action: 'start' | 'stop') {
    setBusy(true); setErr(null);
    try { await (action === 'start' ? ipc.startCapture() : ipc.stopCapture()); reload(); onChanged(); } catch (e) { setErr(e instanceof Error ? e.message : 'Could not change capture.'); } finally { setBusy(false); }
  }

  function copy(cmd: string) {
    void navigator.clipboard?.writeText(cmd).then(() => { setCopied(cmd); });
  }

  return (
    <section aria-label="Diagnostics" className="panel" style={{ padding: '0 var(--s-5)' }}>
      {err && <p className="danger toast" role="alert" style={{ paddingTop: 'var(--s-4)' }}>{err}</p>}
      <StateView result={st} onRetry={reload} skeleton="block">
        {(s) => (
          <>
            <div className="section">
              <h3>Full capture (per-app bytes)</h3>
              <p aria-live="polite">{busy && s.capture !== 'running' ? 'Waiting for the administrator prompt. Look for the Windows shield window or a blinking taskbar icon.' : CAPTURE_TEXT[s.capture]}</p>
              <p className="hint">Per-app tracking reads Windows kernel network events, which needs administrator permission. Hawkbyte asks once each time you start it and runs a small separate helper that accepts no commands and writes no files.</p>
              {s.capture === 'running' ? (
                <button type="button" className={busy ? 'btn is-busy' : 'btn'} disabled={busy} onClick={() => run('stop')}>Stop capture</button>
              ) : (
                <button type="button" className={busy ? 'btn primary is-busy' : 'btn primary'} disabled={busy || s.capture === 'starting'} onClick={() => run('start')}>Start full capture</button>
              )}
              {s.beat && <p className="hint">Events read: {s.beat.parsed.toLocaleString()} · dropped: {s.beat.dropped.toLocaleString()}</p>}
            </div>

            <div className="section">
              <h3>Current network</h3>
              {s.network ? (
                <dl className="facts">
                  <div><dt>Name</dt><dd>{s.network.name}</dd></div>
                  <div><dt>Type</dt><dd>{s.network.kind}</dd></div>
                  <div><dt>Windows treats it as metered</dt><dd>{s.network.metered ? 'Yes' : 'No'}</dd></div>
                </dl>
              ) : <p className="muted">Offline: no internet connection.</p>}
              {s.network && !s.network.metered && s.network.kind === 'wifi' && (
                <p className="hint">Tip: if this is a phone hotspot, set it to “Metered connection” in Windows Settings &gt; Network &amp; internet &gt; Wi-Fi so Windows also limits background downloads.</p>
              )}
            </div>

            <div className="section">
              <h3>About</h3>
              <dl className="facts">
                <div><dt>Version</dt><dd>{s.version}</dd></div>
                <div><dt>Database schema</dt><dd>{s.schema_version}</dd></div>
                <div><dt>License</dt><dd>AGPL-3.0-or-later</dd></div>
              </dl>
            </div>

            <div className="section">
              <h3>Check it with Windows’ own tools</h3>
              <p className="hint">Handy to confirm what Hawkbyte shows. These only read information.</p>
              <ul className="tools">
                {WINDOWS_TOOLS.map((t) => (
                  <li key={t.cmd}>
                    <div><strong>{t.label}</strong> <span className="muted">{t.why}</span></div>
                    <div className="row">
                      <code>{t.cmd}</code>
                      <button type="button" className="linklike" onClick={() => copy(t.cmd)}>{copied === t.cmd ? 'Copied' : 'Copy'}</button>
                    </div>
                  </li>
                ))}
              </ul>
            </div>
          </>
        )}
      </StateView>
    </section>
  );
}
