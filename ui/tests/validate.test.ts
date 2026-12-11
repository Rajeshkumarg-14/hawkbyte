import { test } from 'node:test';
import assert from 'node:assert/strict';
import { validateBudget } from '../src/validate.ts';

test('accepts normal caps', () => {
  assert.deepEqual(validateBudget('20', 'GB', 1), { ok: true, bytes: 20 * 1024 ** 3 });
  assert.deepEqual(validateBudget('500', 'MB', 28), { ok: true, bytes: 500 * 1024 ** 2 });
  assert.deepEqual(validateBudget('1.5', 'GB', 15), { ok: true, bytes: Math.round(1.5 * 1024 ** 3) });
  assert.deepEqual(validateBudget(' 3 ', 'GB', 1), { ok: true, bytes: 3 * 1024 ** 3 });
});

test('rejects empty, non-numeric, zero and negative caps', () => {
  for (const bad of ['', '   ', 'abc', '0', '-5', 'NaN', 'Infinity', '1e999']) {
    assert.equal(validateBudget(bad, 'GB', 1).ok, false, bad);
  }
});

test('rejects absurdly large caps', () => {
  assert.equal(validateBudget('999999999', 'GB', 1).ok, false);
  assert.equal(validateBudget('1e30', 'GB', 1).ok, false);
});

test('reset day must be 1 to 28', () => {
  for (const d of [0, 29, -1, 1.5, Number.NaN]) {
    assert.equal(validateBudget('10', 'GB', d).ok, false, String(d));
  }
  assert.equal(validateBudget('10', 'GB', 28).ok, true);
});

test('error messages are readable sentences', () => {
  const r = validateBudget('', 'GB', 1);
  assert.equal(r.ok, false);
  if (!r.ok) assert.match(r.error, /number/);
});
