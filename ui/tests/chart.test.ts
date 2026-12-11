import { test } from 'node:test';
import assert from 'node:assert/strict';
import { areaPath, ceilingFor, linePath, SLOTS, stepOf, xAt, yAt, type Geometry } from '../src/chart.ts';
import { niceCeil } from '../src/format.ts';

const g: Geometry = { width: 890, height: 100, max: 1000, pad: 5 };

test('the newest sample sits at the right edge and older ones step back one second each', () => {
  assert.equal(xAt(9, 10, g), 890);
  assert.equal(xAt(8, 10, g), 890 - stepOf(890));
  assert.equal(stepOf(890), 10);
  assert.equal(xAt(0, 10, g), 890 - 9 * 10, 'a short history starts part-way across');
  assert.equal(xAt(0, SLOTS, g), 0, 'a full history fills the whole width');
});

test('y maps 0 to the bottom and max to the top, within padding', () => {
  assert.equal(yAt(0, g), 95);
  assert.equal(yAt(1000, g), 5);
  assert.equal(yAt(500, g), 50);
});

test('y is clamped and safe for bad values', () => {
  assert.equal(yAt(5000, g), 5, 'above the ceiling is drawn at the top');
  assert.equal(yAt(-10, g), 95);
  assert.equal(yAt(Number.NaN, g), 95);
  assert.equal(yAt(Number.POSITIVE_INFINITY, g), 95);
});

test('linePath builds one M then L segments', () => {
  const d = linePath([0, 500, 1000], g);
  assert.match(d, /^M[\d.]+ [\d.]+( L[\d.]+ [\d.]+){2}$/);
  assert.equal(linePath([], g), '');
  assert.match(linePath([10], g), /^M[\d.]+ [\d.]+$/);
});

test('areaPath closes along the bottom and needs two points', () => {
  assert.equal(areaPath([], g), '');
  assert.equal(areaPath([5], g), '');
  const d = areaPath([100, 200, 300], g);
  assert.ok(d.endsWith('Z'));
  assert.ok(d.includes(` ${g.height} `), 'goes down to the baseline');
});

test('no NaN ever reaches the path', () => {
  const d = linePath([Number.NaN, 5, Number.POSITIVE_INFINITY, -1], g);
  assert.ok(!d.includes('NaN') && !d.includes('Infinity'));
});

test('ceilingFor is steady: floor, then 1-2-5 steps above the data', () => {
  assert.equal(ceilingFor([], 125_000, niceCeil), 200_000, 'floor 125k rounds up to a 1-2-5 step');
  assert.equal(ceilingFor([100, 200], 125_000, niceCeil), 200_000);
  assert.equal(ceilingFor([3_300_000, 2_000_000], 125_000, niceCeil), 5_000_000);
  assert.equal(ceilingFor([3_300_000], 125_000, niceCeil), ceilingFor([3_300_001], 125_000, niceCeil), 'tiny changes do not move the ceiling');
  assert.ok(ceilingFor([Number.NaN, -5], 125_000, niceCeil) > 0);
});
