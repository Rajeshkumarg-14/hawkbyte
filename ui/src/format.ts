// Pure helpers (no DOM, no React) so they can be unit-tested with node:test.

const UNITS = ['B', 'KB', 'MB', 'GB', 'TB'] as const;

/** Human readable size, base 1024 (matches how Windows and carriers show data). */
export function formatBytes(n: number): string {
  if (!Number.isFinite(n) || n < 0) return '0 B';
  let v = n;
  let i = 0;
  while (v >= 1024 && i < UNITS.length - 1) {
    v /= 1024;
    i += 1;
  }
  const digits = i === 0 || v >= 100 ? 0 : v >= 10 ? 1 : 2;
  return `${v.toFixed(digits)} ${UNITS[i]}`;
}

export function percentOf(part: number, total: number): number {
  if (!(total > 0) || !(part >= 0)) return 0;
  return Math.min(100, Math.round((part / total) * 1000) / 10);
}

export type RangeKey = '1h' | '24h' | '7d' | '30d';

export const RANGE_SECONDS: Record<RangeKey, number> = {
  '1h': 3600,
  '24h': 86_400,
  '7d': 7 * 86_400,
  '30d': 30 * 86_400,
};

export function rangeFor(key: RangeKey, nowSec: number): { from: number; to: number } {
  return { from: nowSec - RANGE_SECONDS[key], to: nowSec };
}

/** Day buckets for ranges longer than two days, hours otherwise. */
export function bucketFor(key: RangeKey): 'hour' | 'day' {
  return RANGE_SECONDS[key] > 2 * 86_400 ? 'day' : 'hour';
}

export function formatTime(ts: number, bucket: 'hour' | 'day' | 'minute'): string {
  const d = new Date(ts * 1000);
  if (bucket === 'day') return d.toLocaleDateString(undefined, { month: 'short', day: 'numeric' });
  return d.toLocaleTimeString(undefined, { hour: '2-digit', minute: '2-digit' });
}

export function formatDuration(seconds: number): string {
  const s = Math.max(0, Math.round(seconds));
  if (s < 60) return `${s}s`;
  const m = Math.floor(s / 60);
  if (m < 60) return `${m}m`;
  const h = Math.floor(m / 60);
  return h < 48 ? `${h}h ${m % 60}m` : `${Math.floor(h / 24)}d ${h % 24}h`;
}

export function protoName(p: number): string {
  return p === 6 ? 'TCP' : p === 17 ? 'UDP' : String(p);
}

/** Sorts rows by total bytes, largest first, without mutating the input. */
export function byTotalDesc<T extends { tx: number; rx: number }>(rows: readonly T[]): T[] {
  return [...rows].sort((a, b) => b.tx + b.rx - (a.tx + a.rx));
}

/** Window of rows to render for a virtualised list. */
export function visibleWindow(
  scrollTop: number,
  viewport: number,
  rowHeight: number,
  count: number,
  overscan = 6,
): { start: number; end: number } {
  if (count <= 0 || rowHeight <= 0) return { start: 0, end: 0 };
  // A stale scroll position (for example after a filter shrank the list) must not run past the end.
  const maxTop = Math.max(0, count * rowHeight - viewport);
  const top = Math.min(Math.max(0, scrollTop), maxTop);
  const start = Math.max(0, Math.floor(top / rowHeight) - overscan);
  const end = Math.min(count, Math.ceil((top + viewport) / rowHeight) + overscan);
  return { start, end: Math.max(start, end) };
}
