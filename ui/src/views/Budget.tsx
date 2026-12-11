import { useState, type FormEvent } from 'react';
import { StateView } from '../components/StateView.tsx';
import { formatBytes, formatTime } from '../format.ts';
import { useAsync } from '../hooks.ts';
import { ipc } from '../ipc.ts';
import { validateBudget, type Unit } from '../validate.ts';
import type { BudgetInput, Period } from '../types.ts';

export function Budget() {
  const [view, reload] = useAsync(() => ipc.budget(), []);
  const [amount, setAmount] = useState('20');
  const [unit, setUnit] = useState<Unit>('GB');
  const [period, setPeriod] = useState<Period>('month');
  const [resetDay, setResetDay] = useState(1);
  const [error, setError] = useState<string | null>(null);
  const [saved, setSaved] = useState(false);
  const [saving, setSaving] = useState(false);

  async function save(e: FormEvent) {
    e.preventDefault();
    setSaved(false);
    const v = validateBudget(amount, unit, resetDay);
    if (!v.ok) { setError(v.error); return; }
    setError(null);
    setSaving(true);
    const b: BudgetInput = { cap_bytes: v.bytes, period, reset_day: resetDay };
    try { await ipc.setBudget(b); setSaved(true); reload(); } catch (err) { setError(err instanceof Error ? err.message : 'Could not save.'); } finally { setSaving(false); }
  }

  async function remove() {
    try { await ipc.setBudget(null); setSaved(false); reload(); } catch (err) { setError(err instanceof Error ? err.message : 'Could not remove.'); }
  }

  return (
    <section aria-label="Data cap" className="panel" style={{ padding: '0 var(--s-5)' }}>
      <div className="section">
        <h3>Current period</h3>
        <p className="hint">Track a hotspot quota. The bar turns amber at 80% and red when you are over the cap; there are no notifications yet. Usage comes from adapter totals, so it works without admin rights.</p>
        <StateView result={view} onRetry={reload} skeleton="block">
          {(b) =>
            b.budget ? (
              <>
                <div className="meter" role="progressbar" aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.min(100, b.percent)} aria-label="Data cap used">
                  <i className={b.over ? 'over' : b.percent >= 80 ? 'warn' : ''} style={{ width: `${Math.min(100, b.percent)}%` }} />
                </div>
                <p><strong>{formatBytes(b.used)}</strong> of {formatBytes(b.budget.cap_bytes)} used ({b.percent}%).{b.over && <strong className="danger"> Over the cap.</strong>}</p>
                <p className="hint">{formatTime(b.period_start, 'day')} to {formatTime(b.period_end, 'day')} · {b.budget.period}{b.budget.period === 'month' ? `, resets on day ${b.budget.reset_day}` : ''}</p>
                <button type="button" className="btn" onClick={remove}>Remove cap</button>
              </>
            ) : (
              <p className="muted">No cap set. Add one below to start tracking.</p>
            )
          }
        </StateView>
      </div>
      <form onSubmit={save} noValidate className="section form" aria-label="Set a data cap">
        <h3>Set a cap</h3>
        <label className="field"><span>Cap</span>
          <span className="row">
            <input inputMode="decimal" value={amount} onChange={(e) => setAmount(e.target.value)} aria-invalid={error ? true : undefined} aria-describedby={error ? 'bg-err' : undefined} />
            <select aria-label="Unit" value={unit} onChange={(e) => setUnit(e.target.value as Unit)}><option>MB</option><option>GB</option></select>
          </span>
        </label>
        <label className="field"><span>Period</span>
          <select value={period} onChange={(e) => setPeriod(e.target.value as Period)}>
            <option value="day">Per day</option><option value="week">Per week (Monday start)</option><option value="month">Per month</option>
          </select>
        </label>
        {period === 'month' && (
          <label className="field"><span>Billing resets on day</span>
            <input type="number" min={1} max={28} value={resetDay} onChange={(e) => setResetDay(Number(e.target.value))} />
          </label>
        )}
        {error && <p id="bg-err" className="danger toast" role="alert">{error}</p>}
        {saved && <p role="status" className="ok toast">Saved.</p>}
        <div><button type="submit" className={saving ? 'btn primary is-busy' : 'btn primary'} disabled={saving}>Save cap</button></div>
      </form>
    </section>
  );
}
