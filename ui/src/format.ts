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

/** Shorten to `max` characters with an ellipsis (never splits a surrogate pair). */
export function truncate(s: string, max: number): string {
  const chars = [...s];
  if (chars.length <= max) return s;
  return `${chars.slice(0, Math.max(1, max - 1)).join('')}…`;
}

const BIT_UNITS = ['bps', 'kbps', 'Mbps', 'Gbps'] as const;

/** Network speeds in bits per second, the way ISPs and speed tests quote them. */
export function formatBitsPerSec(bytesPerSec: number): string {
  if (!Number.isFinite(bytesPerSec) || bytesPerSec <= 0) return '0 bps';
  let v = bytesPerSec * 8;
  let i = 0;
  while (v >= 1000 && i < BIT_UNITS.length - 1) {
    v /= 1000;
    i += 1;
  }
  const digits = i === 0 || v >= 100 ? 0 : v >= 10 ? 1 : 2;
  return `${v.toFixed(digits)} ${BIT_UNITS[i]}`;
}

/** The number and unit of a speed separately, so the UI can size them differently. */
export function splitBitsPerSec(bytesPerSec: number): { value: string; unit: string } {
  const [value = '0', unit = 'bps'] = formatBitsPerSec(bytesPerSec).split(' ');
  return { value, unit };
}

/** Round up to 1, 2 or 5 times a power of ten: a steady chart ceiling that does not jitter. */
export function niceCeil(v: number): number {
  if (!Number.isFinite(v) || v <= 0) return 1;
  const pow = 10 ** Math.floor(Math.log10(v));
  const n = v / pow;
  const step = n <= 1 ? 1 : n <= 2 ? 2 : n <= 5 ? 5 : 10;
  return step * pow;
}

/** Stable hue (0-359) from a name, so each app keeps its colour everywhere. */
export function avatarHue(name: string): number {
  let h = 2166136261; // FNV-1a
  for (let i = 0; i < name.length; i++) {
    h ^= name.charCodeAt(i);
    h = Math.imul(h, 16777619);
  }
  return (h >>> 0) % 360;
}

/** One or two letters for an avatar: "chrome.exe" -> "CH", "Microsoft Teams" -> "MT". */
export function initialsOf(name: string): string {
  const base = name.replace(/\.exe.*$/i, '').trim();
  const words = base.split(/[\s._-]+/).filter(Boolean);
  const letters =
    words.length > 1 ? words.slice(0, 2).map((w) => w[0] ?? '').join('') : (words[0] ?? '').slice(0, 2);
  const clean = letters.replace(/[^\p{L}\p{N}]/gu, '');
  return clean || '?';
}

const RANGE_PHRASE: Record<RangeKey, string> = {
  '1h': 'in the last hour',
  '24h': 'in the last 24 hours',
  '7d': 'in the last 7 days',
  '30d': 'in the last 30 days',
};

export function rangePhrase(key: RangeKey): string {
  return RANGE_PHRASE[key];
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
