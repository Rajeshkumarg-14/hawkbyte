import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  bucketFor,
  byTotalDesc,
  formatBytes,
  formatDuration,
  percentOf,
  protoName,
  rangeFor,
  visibleWindow,
} from '../src/format.ts';

test('formatBytes uses base 1024 and sensible precision', () => {
  assert.equal(formatBytes(0), '0 B');
  assert.equal(formatBytes(1023), '1023 B');
  assert.equal(formatBytes(1024), '1.00 KB');
  assert.equal(formatBytes(1536), '1.50 KB');
  assert.equal(formatBytes(30_047_506), '28.7 MB');
  assert.equal(formatBytes(5 * 1024 ** 3), '5.00 GB');
  assert.equal(formatBytes(250 * 1024 ** 2), '250 MB');
});

test('formatBytes survives garbage', () => {
  assert.equal(formatBytes(-5), '0 B');
  assert.equal(formatBytes(Number.NaN), '0 B');
  assert.equal(formatBytes(Number.POSITIVE_INFINITY), '0 B');
  assert.equal(formatBytes(1024 ** 6), '1048576 TB');
});

test('percentOf is clamped and safe', () => {
  assert.equal(percentOf(50, 200), 25);
  assert.equal(percentOf(1, 3), 33.3);
  assert.equal(percentOf(500, 100), 100);
  assert.equal(percentOf(5, 0), 0);
  assert.equal(percentOf(-1, 10), 0);
});

test('range and bucket selection', () => {
  assert.deepEqual(rangeFor('1h', 10_000), { from: 6_400, to: 10_000 });
  assert.equal(bucketFor('1h'), 'hour');
  assert.equal(bucketFor('24h'), 'hour');
  assert.equal(bucketFor('7d'), 'day');
  assert.equal(bucketFor('30d'), 'day');
});

test('formatDuration', () => {
  assert.equal(formatDuration(5), '5s');
  assert.equal(formatDuration(125), '2m');
  assert.equal(formatDuration(3 * 3600 + 120), '3h 2m');
  assert.equal(formatDuration(3 * 86_400), '3d 0h');
  assert.equal(formatDuration(-4), '0s');
});

test('protoName', () => {
  assert.equal(protoName(6), 'TCP');
  assert.equal(protoName(17), 'UDP');
  assert.equal(protoName(1), '1');
});

test('byTotalDesc sorts without mutating', () => {
  const rows = [
    { id: 1, tx: 1, rx: 1 },
    { id: 2, tx: 50, rx: 50 },
    { id: 3, tx: 10, rx: 0 },
  ];
  const sorted = byTotalDesc(rows);
  assert.deepEqual(sorted.map((r) => r.id), [2, 3, 1]);
  assert.deepEqual(rows.map((r) => r.id), [1, 2, 3]);
});

test('visibleWindow renders only what is on screen', () => {
  assert.deepEqual(visibleWindow(0, 320, 32, 10_000), { start: 0, end: 16 });
  assert.deepEqual(visibleWindow(32_000, 320, 32, 10_000), { start: 994, end: 1016 });
  assert.deepEqual(visibleWindow(0, 320, 32, 5), { start: 0, end: 5 });
  assert.deepEqual(visibleWindow(0, 320, 32, 0), { start: 0, end: 0 });
  // stale scroll position after the list shrank: clamp to the end instead of rendering nothing
  assert.deepEqual(visibleWindow(999_999, 320, 32, 10), { start: 0, end: 10 });
  assert.deepEqual(visibleWindow(999_999, 320, 32, 100), { start: 84, end: 100 });
  assert.deepEqual(visibleWindow(-50, 320, 32, 100), { start: 0, end: 16 });
});
