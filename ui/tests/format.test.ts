import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  formatBitsPerSec,
  niceCeil,
  splitBitsPerSec,
  truncate,
  avatarHue,
  initialsOf,
  rangePhrase,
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

test('avatarHue is stable, in range and varies by name', () => {
  assert.equal(avatarHue('chrome.exe'), avatarHue('chrome.exe'));
  for (const n of ['', 'a', 'chrome.exe', 'msedge.exe', 'Ünïcode.exe', 'x'.repeat(500)]) {
    const h = avatarHue(n);
    assert.ok(Number.isInteger(h) && h >= 0 && h < 360, `${n.slice(0, 10)} -> ${h}`);
  }
  assert.notEqual(avatarHue('chrome.exe'), avatarHue('msedge.exe'));
});

test('initialsOf gives one or two clean letters', () => {
  assert.equal(initialsOf('chrome.exe'), 'ch');
  assert.equal(initialsOf('Microsoft Teams.exe'), 'MT');
  assert.equal(initialsOf('claude.exe.old.1796964166253.24736'), 'cl');
  assert.equal(initialsOf('remoting_network.exe'), 'rn');
  assert.equal(initialsOf('curl.exe'), 'cu');
  assert.equal(initialsOf(''), '?');
  assert.equal(initialsOf('...'), '?');
  assert.equal(initialsOf('7zip.exe'), '7z');
});

test('rangePhrase reads as a sentence', () => {
  assert.equal(rangePhrase('1h'), 'in the last hour');
  assert.equal(rangePhrase('30d'), 'in the last 30 days');
});

test('formatBitsPerSec converts bytes to bits the way speed tests quote them', () => {
  assert.equal(formatBitsPerSec(0), '0 bps');
  assert.equal(formatBitsPerSec(-4), '0 bps');
  assert.equal(formatBitsPerSec(Number.NaN), '0 bps');
  assert.equal(formatBitsPerSec(50), '400 bps');
  assert.equal(formatBitsPerSec(125), '1.00 kbps');
  assert.equal(formatBitsPerSec(3_300_000), '26.4 Mbps');
  assert.equal(formatBitsPerSec(125_000_000), '1.00 Gbps');
  assert.equal(formatBitsPerSec(12_500_000_000_000), '100000 Gbps', 'stays in the top unit');
});

test('splitBitsPerSec separates number and unit', () => {
  assert.deepEqual(splitBitsPerSec(3_300_000), { value: '26.4', unit: 'Mbps' });
  assert.deepEqual(splitBitsPerSec(0), { value: '0', unit: 'bps' });
});

test('niceCeil gives a steady 1-2-5 ceiling', () => {
  assert.equal(niceCeil(0), 1);
  assert.equal(niceCeil(-3), 1);
  assert.equal(niceCeil(Number.NaN), 1);
  assert.equal(niceCeil(0.7), 1);
  assert.equal(niceCeil(1.3), 2);
  assert.equal(niceCeil(2.1), 5);
  assert.equal(niceCeil(5.5), 10);
  assert.equal(niceCeil(3_300_000), 5_000_000);
  assert.equal(niceCeil(5_000_000), 5_000_000, 'an exact step is kept');
  for (const v of [1, 7, 42, 999, 123_456, 9e9]) assert.ok(niceCeil(v) >= v, String(v));
});

test('truncate shortens with an ellipsis and never splits characters', () => {
  assert.equal(truncate('short', 10), 'short');
  assert.equal(truncate('abcdefghij', 6), 'abcde…');
  assert.equal(truncate('abc', 3), 'abc');
  assert.equal(truncate('', 5), '');
  assert.equal(truncate('😀😀😀😀', 3), '😀😀…');
  assert.equal(truncate('abcdef', 0), 'a…', 'always keeps at least one character');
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
