// Input validation shared by the UI. The Rust side validates the same rules again.

export const UNIT = { MB: 1024 ** 2, GB: 1024 ** 3 } as const;
export type Unit = keyof typeof UNIT;

const MAX_CAP_BYTES = 100 * 1024 ** 4;

export type BudgetCheck = { ok: true; bytes: number } | { ok: false; error: string };

export function validateBudget(amount: string, unit: Unit, resetDay: number): BudgetCheck {
  const n = Number(amount);
  if (amount.trim() === '' || !Number.isFinite(n)) return { ok: false, error: 'Enter the data cap as a number.' };
  if (n <= 0) return { ok: false, error: 'The cap must be greater than zero.' };
  const bytes = Math.round(n * UNIT[unit]);
  if (!Number.isSafeInteger(bytes) || bytes > MAX_CAP_BYTES) return { ok: false, error: 'That cap is too large.' };
  if (!Number.isInteger(resetDay) || resetDay < 1 || resetDay > 28) {
    return { ok: false, error: 'Reset day must be between 1 and 28.' };
  }
  return { ok: true, bytes };
}
