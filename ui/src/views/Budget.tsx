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

  async function save(e: FormEvent) {
    e.preventDefault();
    setSaved(false);
    const v = validateBudget(amount, unit, resetDay);
    if (!v.ok) { setError(v.error); return; }
    setError(null);
    const b: BudgetInput = { cap_bytes: v.bytes, period, reset_day: resetDay };
    try { await ipc.setBudget(b); setSaved(true); reload(); } catch (err) { setError(err instanceof Error ? err.message : 'Could not save.'); }
  }

  async function remove() {
    try { await ipc.setBudget(null); setSaved(false); reload(); } catch (err) { setError(err instanceof Error ? err.message : 'Could not remove.'); }
  }

  return (
    <section aria-labelledby="bg-h">
      <h2 id="bg-h">Data cap</h2>
      <p className="hint">Track a hotspot quota. Hawkbyte warns at 50%, 80% and 100% of the cap, once per period.</p>
      <StateView result={view} onRetry={reload}>
        {(b) => (
          <div className="card">
            {b.budget ? (
              <>
                <div className="meter" role="progressbar" aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.min(100, b.percent)} aria-label="Data cap used">
                  <i className={b.over ? 'over' : b.percent >= 80 ? 'warn' : ''} style={{ width: `${Math.min(100, b.percent)}%` }} />
                </div>
                <p><strong>{formatBytes(b.used)}</strong> of {formatBytes(b.budget.cap_bytes)} used ({b.percent}%).{b.over && <strong className="danger"> Over the cap.</strong>}</p>
                <p className="hint">Period: {formatTime(b.period_start, 'day')} to {formatTime(b.period_end, 'day')} ({b.budget.period}, resets on day {b.budget.reset_day}). Counted from adapter totals, so it works without admin rights.</p>
                <button type="button" className="btn" onClick={remove}>Remove cap</button>
              </>
            ) : <p>No cap set.</p>}
          </div>
        )}
      </StateView>
      <form onSubmit={save} noValidate className="card form" aria-label="Set a data cap">
        <label className="field"><span>Cap</span>
          <span className="row">
            <input inputMode="decimal" value={amount} onChange={(e) => setAmount(e.target.value)} aria-invalid={error ? true : undefined} aria-describedby={error ? 'bg-err' : undefined} />
            <select aria-label="Unit" value={unit} onChange={(e) => setUnit(e.target.value as Unit)}><option>MB</option><option>GB</option></select>
          </span>
        </label>
        <label className="field"><span>Period</span>
          <select value={period} onChange={(e) => setPeriod(e.target.value as Period)}>
            <option value="day">Per day</option><option value="week">Per week (Mon start)</option><option value="month">Per month</option>
          </select>
        </label>
        {period === 'month' && (
          <label className="field"><span>Billing resets on day</span>
            <input type="number" min={1} max={28} value={resetDay} onChange={(e) => setResetDay(Number(e.target.value))} />
          </label>
        )}
        {error && <p id="bg-err" className="danger" role="alert">{error}</p>}
        {saved && <p role="status" className="ok">Saved.</p>}
        <button type="submit" className="btn primary">Save cap</button>
      </form>
    </section>
  );
}
