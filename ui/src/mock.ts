// Preview-only fake backend so the UI can be developed and tested in a normal browser.
// It is removed from the shipped bundle (see build.mjs: __PREVIEW__ is false there).
import type {
  AppNetworkUsage,
  AppUsage,
  BudgetInput,
  BudgetView,
  FlowRow,
  NetworkInfo,
  NetworkUsage,
  Range,
  Settings,
  SpanRow,
  Status,
  TimelinePoint,
} from './types.ts';

// Small deterministic PRNG so screenshots and tests are stable.
function rng(seed: number) {
  let s = seed >>> 0;
  return () => {
    s = (Math.imul(s, 1664525) + 1013904223) >>> 0;
    return s / 4294967296;
  };
}

const NOW = Math.floor(Date.now() / 1000 / 3600) * 3600; // unix seconds, top of the hour
const NETS: NetworkInfo[] = [
  { network_id: 1, name: "My Phone Hotspot", kind: 'wifi' },
  { network_id: 2, name: 'Home WiFi', kind: 'wifi' },
];
const APPS = [
  ['chrome.exe', 40], ['msedge.exe', 22], ['Teams.exe', 14], ['OneDrive.exe', 9], ['svchost.exe', 8],
  ['steam.exe', 30], ['Code.exe', 6], ['Spotify.exe', 11], ['curl.exe', 2], ['docker.exe', 18],
  ['claude.exe', 5], ['WhatsApp.exe', 4],
] as const;
const MB = 1024 * 1024;

interface HourRow { app: number; net: number; hour: number; tx: number; rx: number }
interface FlowRec { id: number; app: number; net: number; ip: string; port: number; proto: number; asn: number; country: string; org: string; sessions: [number, number][] }

const r = rng(42);
const hours: HourRow[] = [];
for (let a = 0; a < APPS.length; a++) {
  const w = APPS[a]![1];
  for (let h = 30 * 24; h >= 0; h--) {
    const hour = NOW / 3600 - h;
    const active = r() < 0.55 + (w > 15 ? 0.25 : 0);
    if (!active) continue;
    const net = r() < 0.7 ? 0 : 1;
    const rx = Math.floor(r() * w * MB * (0.3 + r()));
    hours.push({ app: a, net, hour, tx: Math.floor(rx * (0.05 + r() * 0.1)), rx });
  }
}
const ORGS = ['CLOUDFLARENET', 'GOOGLE', 'MICROSOFT-CORP', 'AMAZON-02', 'AKAMAI-ASN1', 'FASTLY', 'META', 'RAILTEL'];
const flows: FlowRec[] = [];
let fid = 1;
for (let a = 0; a < APPS.length; a++) {
  const count = a === 0 ? 1500 : 8 + Math.floor(r() * 30); // chrome gets many to exercise virtual scrolling
  for (let i = 0; i < count; i++) {
    const sessions: [number, number][] = [];
    const n = 1 + Math.floor(r() * 3);
    for (let k = 0; k < n; k++) {
      const start = NOW - Math.floor(r() * 72 * 3600);
      sessions.push([start, start + (1 + Math.floor(r() * 90)) * 60]);
    }
    flows.push({
      id: fid++, app: a, net: r() < 0.7 ? 0 : 1,
      ip: `${20 + Math.floor(r() * 180)}.${Math.floor(r() * 255)}.${Math.floor(r() * 255)}.${1 + Math.floor(r() * 253)}`,
      port: r() < 0.8 ? 443 : 80, proto: r() < 0.85 ? 6 : 17,
      asn: 13335 + Math.floor(r() * 5000), country: ['US', 'IN', 'IE', 'SG', 'DE'][Math.floor(r() * 5)]!,
      org: ORGS[Math.floor(r() * ORGS.length)]!, sessions,
    });
  }
}

const inRange = (hr: number, rg: Range) => hr * 3600 >= Math.floor(rg.from / 3600) * 3600 && hr * 3600 < rg.to;
const flowBytes = (f: FlowRec, rg: Range) => {
  let rx = 0;
  let first = Infinity;
  let last = 0;
  for (const [s, e] of f.sessions) {
    const a = Math.max(s, rg.from);
    const b = Math.min(e, rg.to);
    if (b > a) { rx += Math.floor((b - a) * (900 + (f.id % 7) * 300)); first = Math.min(first, a); last = Math.max(last, b); }
  }
  return { rx, tx: Math.floor(rx * 0.08), first, last };
};

declare const __DEMO__: boolean;
// The public web demo starts with capture on, so every screen has something to show.
let capture: Status['capture'] = __DEMO__ ? 'running' : 'off';
let startWithWindows = false;
let budget: BudgetInput | null = { cap_bytes: 20 * 1024 * MB, period: 'month', reset_day: 1 };

function budgetView(): BudgetView {
  const used = hours.filter((h) => h.net === 0 && h.hour * 3600 >= NOW - 10 * 86_400).reduce((s, h) => s + h.tx + h.rx, 0);
  const percent = budget ? Math.floor((used * 100) / budget.cap_bytes) : 0;
  return {
    budget, used, period_start: NOW - 10 * 86_400, period_end: NOW + 20 * 86_400, percent,
    crossed: budget ? [50, 80, 100].filter((p) => p <= percent).pop() ?? null : null, over: budget ? used >= budget.cap_bytes : false,
  };
}

const delay = <T>(v: T, ms = 120) => new Promise<T>((res) => setTimeout(() => res(v), ms));

// ---- live widgets: a smooth random walk so the speed chart and top-5 reordering look real ----
const live = rng(7);
let speedRx = 3_500_000; // bytes per second
let speedTx = 220_000;
const speedHist: { t: number; rx: number; tx: number }[] = [];
const appRates = new Map<string, number>(APPS.map(([n, w]) => [n, w * 9_000 * live()]));

function liveSnapshot() {
  const t = Math.floor(Date.now() / 1000);
  speedRx = Math.max(40_000, Math.min(11_000_000, speedRx * (0.82 + live() * 0.38)));
  speedTx = Math.max(5_000, Math.min(1_200_000, speedTx * (0.8 + live() * 0.4)));
  if (speedHist.length === 0) {
    for (let i = 90; i > 0; i--) speedHist.push({ t: t - i, rx: speedRx * (0.6 + live() * 0.8), tx: speedTx * (0.6 + live() * 0.8) });
  }
  const last = speedHist[speedHist.length - 1];
  if (!last || last.t !== t) speedHist.push({ t, rx: speedRx, tx: speedTx });
  while (speedHist.length > 90) speedHist.shift();
  for (const [n, r] of appRates) appRates.set(n, Math.max(500, r * (0.7 + live() * 0.65)));
  const top = capture === 'running'
    ? [...appRates.entries()].sort((a, b) => b[1] - a[1]).slice(0, 5).map(([name, rx]) => ({ name, path: `C:\\Program Files\\${name}`, rx, tx: rx * 0.07 }))
    : [];
  return { rx: speedRx, tx: speedTx, history: [...speedHist], top, capture, network: { name: "My Phone Hotspot", kind: 'wifi', metered: false }, window_secs: 8 };
}

export async function mockInvoke(cmd: string, a: Record<string, unknown>): Promise<unknown> {
  const rg = a['range'] as Range | undefined;
  const net = (a['network_id'] as number | null | undefined) ?? undefined;
  const q = new URLSearchParams(location.search).get('state');
  if (q === 'error') throw new Error('Database is locked. Close other copies of Hawkbyte and try again.');
  if (q === 'empty' && ['usage_by_app', 'usage_by_network', 'app_network_matrix', 'timeline', 'flows_for_app', 'flow_spans', 'flow_samples'].includes(cmd)) return delay([]);
  if (q === 'slow') await delay(null, 1800);

  switch (cmd) {
    case 'get_status': {
      const s: Status = {
        version: '0.2.0', capture, schema_version: 1,
        network: { name: "My Phone Hotspot", kind: 'wifi', metered: false },
        beat: capture === 'running' ? { parsed: 48213, dropped: 0 } : null,
        storage_ok: q !== 'storage',
        notice: q === 'notice' ? 'Your usage history file was damaged, so Hawkbyte started a new one. The old file was kept as hawkbyte.db.damaged-1796964166.' : null,
      };
      return delay(s, 40);
    }
    case 'get_live': return delay(liveSnapshot(), 20);
    case 'get_today': {
      const startHour = Math.floor(NOW / 86_400) * 24;
      const rows = hours.filter((h) => h.hour >= startHour);
      return delay({ tx: rows.reduce((s, h) => s + h.tx, 0), rx: rows.reduce((s, h) => s + h.rx, 0), since: startHour * 3600 }, 40);
    }
    case 'list_networks': return delay(NETS);
    case 'usage_by_app': {
      const m = new Map<number, AppUsage>();
      for (const h of hours) {
        if (!rg || !inRange(h.hour, rg) || (net && NETS[h.net]!.network_id !== net)) continue;
        const cur = m.get(h.app) ?? { app_id: h.app + 1, name: APPS[h.app]![0], path: `C:\\Program Files\\${APPS[h.app]![0]}`, tx: 0, rx: 0 };
        cur.tx += h.tx; cur.rx += h.rx; m.set(h.app, cur);
      }
      return delay([...m.values()].sort((x, y) => y.tx + y.rx - (x.tx + x.rx)).slice(0, Number(a['limit'] ?? 200)));
    }
    case 'usage_by_network': {
      const out: NetworkUsage[] = NETS.map((n, i) => {
        const rows = hours.filter((h) => h.net === i && rg && inRange(h.hour, rg));
        return { ...n, tx: rows.reduce((s, h) => s + h.tx, 0), rx: rows.reduce((s, h) => s + h.rx, 0), apps: new Set(rows.map((h) => h.app)).size };
      }).filter((n) => n.tx + n.rx > 0);
      return delay(out.sort((x, y) => y.tx + y.rx - (x.tx + x.rx)));
    }
    case 'app_network_matrix': {
      const m = new Map<string, AppNetworkUsage>();
      for (const h of hours) {
        if (!rg || !inRange(h.hour, rg)) continue;
        const k = `${h.app}-${h.net}`;
        const cur = m.get(k) ?? { app_id: h.app + 1, app_name: APPS[h.app]![0], network_id: NETS[h.net]!.network_id, network_name: NETS[h.net]!.name, tx: 0, rx: 0 };
        cur.tx += h.tx; cur.rx += h.rx; m.set(k, cur);
      }
      return delay([...m.values()].sort((x, y) => y.tx + y.rx - (x.tx + x.rx)));
    }
    case 'timeline': {
      const bucketSecs = a['bucket'] === 'day' ? 86_400 : 3600;
      const app = a['app_id'] as number | null;
      const m = new Map<number, TimelinePoint>();
      for (const h of hours) {
        if (!rg || !inRange(h.hour, rg) || (app && h.app + 1 !== app) || (net && NETS[h.net]!.network_id !== net)) continue;
        const ts = Math.floor((h.hour * 3600) / bucketSecs) * bucketSecs;
        const cur = m.get(ts) ?? { ts, tx: 0, rx: 0 };
        cur.tx += h.tx; cur.rx += h.rx; m.set(ts, cur);
      }
      return delay([...m.values()].sort((x, y) => x.ts - y.ts));
    }
    case 'flows_for_app': {
      const app = Number(a['app_id']) - 1;
      const rows: FlowRow[] = [];
      for (const f of flows) {
        if (f.app !== app || !rg) continue;
        const b = flowBytes(f, rg);
        if (b.rx === 0) continue;
        rows.push({ flow_id: f.id, remote_ip: f.ip, remote_port: f.port, proto: f.proto, scope: 0, asn: f.asn, country: f.country, org: f.org, first_ts: b.first, last_ts: b.last, tx: b.tx, rx: b.rx });
      }
      rows.sort((x, y) => y.tx + y.rx - (x.tx + x.rx));
      const off = Number(a['offset'] ?? 0);
      return delay(rows.slice(off, off + Number(a['limit'] ?? 1000)));
    }
    case 'flow_samples': {
      const f = flows.find((x) => x.id === Number(a['flow_id']));
      if (!f || !rg) return delay([]);
      const pts: TimelinePoint[] = [];
      for (const [s, e] of f.sessions) {
        for (let t = Math.floor(s / 60) * 60; t < e; t += 60) {
          if (t < rg.from || t >= rg.to) continue;
          const rx = 900 * 60 + ((t / 60 + f.id) % 9) * 40_000;
          pts.push({ ts: t, rx, tx: Math.floor(rx * 0.08) });
        }
      }
      return delay(pts.sort((x, y) => x.ts - y.ts));
    }
    case 'flow_spans': {
      const app = a['app_id'] as number | null;
      const rows: SpanRow[] = [];
      for (const f of flows) {
        if ((app && f.app + 1 !== app) || !rg) continue;
        const b = flowBytes(f, rg);
        if (b.rx === 0) continue;
        rows.push({ flow_id: f.id, app_id: f.app + 1, app_name: APPS[f.app]![0], remote_ip: f.ip, remote_port: f.port, proto: f.proto, start_ts: b.first, end_ts: b.last, tx: b.tx, rx: b.rx });
      }
      return delay(rows.sort((x, y) => x.start_ts - y.start_ts).slice(0, Number(a['limit'] ?? 2000)));
    }
    case 'get_settings': return delay<Settings>({ start_with_windows: startWithWindows, start_effective: startWithWindows, minute_days: 14, hour_days: 90, geo_rows: 0 });
    case 'set_start_with_windows': startWithWindows = Boolean(a['enabled']); return delay<Settings>({ start_with_windows: startWithWindows, start_effective: startWithWindows, minute_days: 14, hour_days: 90, geo_rows: 0 });
    case 'get_budget': return delay(budgetView());
    case 'set_budget': budget = (a['budget'] as BudgetInput | null) ?? null; return delay(budgetView());
    case 'start_capture': capture = 'running'; return mockInvoke('get_status', {});
    case 'stop_capture': capture = 'off'; return mockInvoke('get_status', {});
    case 'export_data': return delay('Downloads\\hawkbyte-20261210-1605.csv');
    default: throw new Error('Unknown command');
  }
}
