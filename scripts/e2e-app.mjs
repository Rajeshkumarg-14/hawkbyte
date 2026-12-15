// End-to-end test of the real app. No dependencies (Node 22+ has fetch and WebSocket built in).
//
//   node scripts/e2e-app.mjs [path-to-hawkbyte.exe] [screenshot-folder]
//
// It starts the app with an isolated data folder, attaches to its web view through WebView2's
// localhost debug port (set only for this test), and drives the app's real commands. Full capture
// needs one administrator (UAC) approval, which you give when the prompt appears.
import { spawn, execFileSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync, existsSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';

const exe = resolve(process.argv[2] ?? 'target/release/hawkbyte.exe');
const shots = process.argv[3] && !process.argv[3].startsWith('--') ? resolve(process.argv[3]) : null;
// --skip-capture: skip the steps that need an administrator (UAC) approval and live traffic.
const skipCapture = process.argv.includes('--skip-capture');
const PORT = 9333;
const BODY = 30_000_000;
if (!existsSync(exe)) throw new Error(`Build first, missing ${exe}`);
if (shots) mkdirSync(shots, { recursive: true });

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const sandbox = mkdtempSync(join(tmpdir(), 'hawkbyte-e2e-'));
const results = [];
const check = (ok, what, extra = '') => {
  results.push(ok);
  console.log(`  [${ok ? 'PASS' : 'FAIL'}] ${what}${extra ? ` (${extra})` : ''}`);
};

const app = spawn(exe, [], {
  env: { ...process.env, LOCALAPPDATA: sandbox, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${PORT}` },
  stdio: 'ignore',
});
let exited = false;
app.on('exit', () => { exited = true; });

// Chrome DevTools Protocol client for THIS app's own window (localhost debug port, test only).
// inPage runs a script string that this file builds from constants and JSON.stringify output;
// it never evaluates external or user-supplied text.
class Cdp {
  constructor(ws) { this.ws = ws; this.id = 0; this.pending = new Map(); ws.onmessage = (m) => { const d = JSON.parse(m.data); this.pending.get(d.id)?.(d); }; }
  send(method, params = {}) { const id = ++this.id; return new Promise((res) => { this.pending.set(id, res); this.ws.send(JSON.stringify({ id, method, params })); }); }
  async inPage(expr) {
    const r = await this.send('Runtime.evaluate', { expression: expr, awaitPromise: true, returnByValue: true });
    if (r.result?.exceptionDetails) throw new Error(r.result.exceptionDetails.exception?.description ?? 'page error');
    return r.result?.result?.value;
  }
}

async function attach() {
  for (let i = 0; i < 80; i++) {
    try {
      const list = await (await fetch(`http://127.0.0.1:${PORT}/json`)).json();
      const page = list.find((t) => t.type === 'page' && t.webSocketDebuggerUrl);
      if (page) {
        const ws = new WebSocket(page.webSocketDebuggerUrl);
        await new Promise((res, rej) => { ws.onopen = res; ws.onerror = rej; });
        return new Cdp(ws);
      }
    } catch { /* not up yet */ }
    await sleep(500);
  }
  throw new Error('could not attach to the app window');
}

async function shot(cdp, name) {
  if (!shots) return;
  const r = await cdp.send('Page.captureScreenshot', { format: 'png' });
  writeFileSync(join(shots, name), Buffer.from(r.result.data, 'base64'));
}

let cdp;
let exitCode = 1;
try {
  console.log(`Hawkbyte app end-to-end test (isolated data in a temp folder)`);
  cdp = await attach();
  const invoke = (cmd, args = {}) => cdp.inPage(`window.__TAURI_INTERNALS__.invoke(${JSON.stringify(cmd)}, { args: ${JSON.stringify(args)} })`);
  const waitFor = async (expr, ms, step = 400) => { const end = Date.now() + ms; while (Date.now() < end) { if (await cdp.inPage(expr).catch(() => false)) return true; await sleep(step); } return false; };

  console.log('1. window and interface');
  check(await waitFor(`document.querySelectorAll('.nav-item').length === 6`, 20_000), 'the React UI rendered inside the real window');
  check((await cdp.inPage('document.title')) === 'Hawkbyte', 'window title');
  const mocked = await cdp.inPage(`document.body.textContent.includes('Home WiFi')`);
  check(mocked === false, 'no mock data in the shipped build');

  console.log('2. status from the real backend');
  const st = await invoke('get_status');
  check(/^\d+\.\d+\.\d+$/.test(st.version) && st.schema_version === 1, 'version and schema', `v${st.version}, schema ${st.schema_version}`);
  check(st.capture === 'off', 'capture starts off');
  check(!!st.network?.name, 'active network detected', st.network ? `${st.network.name} / ${st.network.kind}` : 'offline');
  check(st.storage_ok === true, 'storage is healthy');
  check(st.notice === null, 'no startup notice on a clean database');
  await shot(cdp, '1-usage-empty.png');

  console.log('2b. live widgets: data and page memory');
  const lv = await invoke('get_live');
  check(typeof lv.rx === 'number' && typeof lv.tx === 'number' && lv.rx >= 0 && lv.tx >= 0, 'live speed is a pair of non-negative numbers');
  check(Array.isArray(lv.history) && Array.isArray(lv.top) && lv.window_secs === 8, 'live view has history, top list and window');
  check(lv.top.length <= 5, 'top list holds at most five apps');
  if (!skipCapture) {
    /* with capture the top list is checked against real traffic below */
  } else {
    check(lv.capture !== 'running' && lv.top.length === 0, 'with capture off the top list is empty (nothing is guessed)');
  }
  const td = await invoke('get_today');
  check(td.tx >= 0 && td.rx >= 0 && td.since > 0 && td.since <= Math.floor(Date.now() / 1000), 'today totals and local midnight are sane');
  await cdp.inPage(`[...document.querySelectorAll('.nav-item')].find((b) => b.title === 'Live').click()`);
  await cdp.send('HeapProfiler.enable');
  await cdp.send('HeapProfiler.collectGarbage');
  const heap0 = (await cdp.send('Runtime.getHeapUsage')).result.usedSize;
  await sleep(25_000); // the Live page polls once a second the whole time
  await cdp.send('HeapProfiler.collectGarbage');
  const heap1 = (await cdp.send('Runtime.getHeapUsage')).result.usedSize;
  const growthMB = (heap1 - heap0) / 1048576;
  check(growthMB < 3, 'page memory stays flat after 25 s of live updates', `${growthMB.toFixed(2)} MB change`);
  const liveRows = await cdp.inPage(`document.querySelectorAll('.widget').length`);
  check(liveRows === 4, 'four live widgets are on screen');

  console.log('3. command allowlist and validation');
  const denied = await cdp.inPage(`window.__TAURI_INTERNALS__.invoke('not_a_command', { args: {} }).then(() => 'ALLOWED', () => 'denied')`);
  check(denied === 'denied', 'unknown commands are rejected');
  const badRange = await cdp.inPage(`window.__TAURI_INTERNALS__.invoke('usage_by_app', { args: { range: { from: 50, to: 10 } } }).then(() => 'ALLOWED', (e) => String(e))`);
  check(badRange !== 'ALLOWED', 'a backwards time range is rejected by Rust', String(badRange).slice(0, 60));
  const extra = await cdp.inPage(`window.__TAURI_INTERNALS__.invoke('get_settings_x', { args: {} }).then(() => 'ALLOWED', () => 'denied')`);
  check(extra === 'denied', 'unlisted command names are not callable');
  const unknownField = await cdp.inPage(`window.__TAURI_INTERNALS__.invoke('set_start_with_windows', { args: { enabled: false, evil: 1 } }).then(() => 'ALLOWED', () => 'denied')`);
  check(unknownField === 'denied', 'unknown argument fields are rejected');

  let range = { from: Math.floor(Date.now() / 1000) - 900, to: Math.floor(Date.now() / 1000) + 60 };
  if (!skipCapture) {
  console.log('4. full capture (approve the administrator prompt when it appears)');
  await cdp.inPage(`[...document.querySelectorAll('.nav-item')].find((b) => b.title === 'Diagnostics').click()`);
  await sleep(600);
  await shot(cdp, '2-diagnostics-off.png');
  await cdp.send('Page.bringToFront'); // a foreground window gets the UAC prompt in front too
  const t0 = Date.now();
  const started = await cdp.inPage(`window.__TAURI_INTERNALS__.invoke('start_capture', { args: {} }).then((s) => s.capture, (e) => 'ERR: ' + e)`);
  console.log(`     start_capture returned after ${Date.now() - t0} ms -> ${started}`);
  console.log('     (an instant return means Windows never showed the prompt; a slow one means it was answered)');
  let running = false;
  const until = Date.now() + 90_000;
  while (Date.now() < until) {
    const s = await invoke('get_status');
    if (s.capture === 'running') { running = true; break; }
    if (s.capture === 'declined' || s.capture === 'error') break;
    await sleep(700);
  }
  check(running, 'collector connected and capture is running');
  if (!running) throw new Error('capture did not start; cannot continue the traffic checks');

  console.log('5. real traffic through the whole pipeline');
  const curl = spawn('curl.exe', ['-s', '-o', 'NUL', '-m', '60', `https://speed.cloudflare.com/__down?bytes=${BODY}`], { stdio: 'ignore' });
  // Watch the live top-5 while the download runs: the busiest app right now must show up in it.
  let curlDone = false;
  const finished = new Promise((r) => curl.on('exit', () => { curlDone = true; r(undefined); }));
  let seenInTop = false;
  let peakRate = 0;
  let sorted = true;
  const watcher = (async () => {
    while (!curlDone) {
      const l = await invoke('get_live');
      const mine = l.top.find((a) => /^curl\.exe$/i.test(a.name));
      if (mine) { seenInTop = true; peakRate = Math.max(peakRate, mine.rx); }
      for (let i = 1; i < l.top.length; i++) if (l.top[i].rx + l.top[i].tx > l.top[i - 1].rx + l.top[i - 1].tx) sorted = false;
      await sleep(700);
    }
  })();
  await finished;
  await watcher;
  check(seenInTop, 'the live top list showed curl.exe while it was downloading');
  check(peakRate > 100_000, 'its live rate looked like a real download', `${Math.round(peakRate / 1024)} KB/s peak`);
  check(sorted, 'the live top list was always sorted busiest first');
  // Data takes a few seconds to land: ETW flush (1 s) + collector tick (1 s) + writer batch (5 s).
  // Poll until the full payload is visible instead of guessing a delay; a real loss would time out.
  let now = Math.floor(Date.now() / 1000);
  range = { from: now - 900, to: now + 60 };
  let apps = [];
  const landBy = Date.now() + 30_000;
  while (Date.now() < landBy) {
    now = Math.floor(Date.now() / 1000);
    range = { from: now - 900, to: now + 60 };
    apps = await invoke('usage_by_app', { range, network_id: null, limit: 50 });
    if ((apps.find((a) => /^curl\.exe$/i.test(a.name))?.rx ?? 0) >= BODY) break;
    await sleep(1000);
  }
  const c = apps.find((a) => /^curl\.exe$/i.test(a.name));
  check(!!c, 'curl.exe appears in the app view');
  check(c && c.rx >= BODY && c.rx <= BODY * 1.02, 'curl bytes match the 30,000,000 B payload (0..+2%)', c ? `${c.rx} B` : 'missing');
  const nets = await invoke('usage_by_network', { range });
  check(nets.some((n) => n.name === st.network?.name && n.rx >= BODY), 'the Wi-Fi view includes it', st.network?.name);
  const matrix = await invoke('app_network_matrix', { range, limit: 100 });
  check(matrix.some((m) => /^curl\.exe$/i.test(m.app_name) && m.network_name === st.network?.name), 'the app x Wi-Fi matrix has (curl.exe, this network)');
  const sumApps = apps.reduce((s, a) => s + a.tx + a.rx, 0);
  const sumNets = nets.reduce((s, n) => s + n.tx + n.rx, 0);
  check(sumApps === sumNets, 'app total equals Wi-Fi total', `${sumApps} B`);
  if (c) {
    const flows = await invoke('flows_for_app', { app_id: c.app_id, range, limit: 20, offset: 0 });
    check(flows.length > 0 && flows.reduce((s, f) => s + f.rx, 0) === c.rx, 'drilldown: remote hosts add up to the app total');
    const pts = await invoke('flow_samples', { flow_id: flows[0].flow_id, range });
    check(pts.length > 0, 'drilldown: per-minute samples exist');
    const spans = await invoke('flow_spans', { range, app_id: c.app_id, limit: 50 });
    check(spans.length > 0 && spans[0].end_ts > spans[0].start_ts, 'waterfall spans exist');
  }
  const status = await invoke('get_status');
  check(status.beat && status.beat.parsed > 0 && status.beat.dropped === 0, 'collector heartbeat: events read, none dropped', status.beat ? `${status.beat.parsed} read` : '');
  const adapterTotals = await invoke('get_budget');
  check(typeof adapterTotals.used === 'number', 'budget view reads adapter totals');
  await cdp.inPage(`[...document.querySelectorAll('.nav-item')].find((b) => b.title === 'Usage').click()`);
  await cdp.inPage(`[...document.querySelectorAll('.seg input')].find((i) => i.value === '1h').click()`);
  await sleep(1500);
  await shot(cdp, '3-usage-with-data.png');
  } else {
    console.log('4-5. skipped (--skip-capture): no administrator prompt and no traffic checks');
    await cdp.inPage(`[...document.querySelectorAll('.nav-item')].find((b) => b.title === 'Diagnostics').click()`);
    await sleep(900);
    await shot(cdp, '2-diagnostics-off.png');
  }

  console.log('6. export, budget and start-with-Windows (restored afterwards)');
  const csvPath = await invoke('export_data', { kind: 'csv', range });
  check(/hawkbyte-\d{8}-\d{4}\.csv$/.test(csvPath), 'export file name is chosen by the backend', csvPath.split('\\').pop());
  const csv = existsSync(csvPath) ? readFileSync(csvPath, 'utf8') : '';
  check(csv.startsWith('app,network,sent_bytes,received_bytes') && (skipCapture || /curl\.exe/i.test(csv)), skipCapture ? 'CSV has the header' : 'CSV has the header and the curl row');
  if (existsSync(csvPath)) rmSync(csvPath); // remove the test artifact from Downloads
  const pathInjection = await cdp.inPage(`window.__TAURI_INTERNALS__.invoke('export_data', { args: { kind: 'csv', range: ${JSON.stringify(range)}, path: 'C:/x.csv' } }).then(() => 'ALLOWED', () => 'denied')`);
  check(pathInjection === 'denied', 'the UI cannot choose the export path');
  const b1 = await invoke('set_budget', { budget: { cap_bytes: 20 * 1024 ** 3, period: 'month', reset_day: 1 } });
  check(b1.budget?.cap_bytes === 20 * 1024 ** 3 && b1.percent >= 0, 'budget saved and evaluated');
  const bBad = await cdp.inPage(`window.__TAURI_INTERNALS__.invoke('set_budget', { args: { budget: { cap_bytes: 0, period: 'month', reset_day: 1 } } }).then(() => 'ALLOWED', () => 'denied')`);
  check(bBad === 'denied', 'a zero cap is rejected');
  await invoke('set_budget', { budget: null });
  const before = await invoke('get_settings');
  const on = await invoke('set_start_with_windows', { enabled: true });
  check(on.start_with_windows === true && on.start_effective === true, 'start with Windows turns on and Windows allows it');
  const off = await invoke('set_start_with_windows', { enabled: false });
  check(off.start_with_windows === before.start_with_windows, 'start with Windows restored to its original state');

  console.log('7. stop');
  const stopped = await invoke('stop_capture');
  check(stopped.capture === 'off', 'capture stops');
  await sleep(3500);
  let collectorGone = true;
  try { collectorGone = !/hawkbyte-collector/i.test(execFileSync('tasklist', ['/FI', 'IMAGENAME eq hawkbyte-collector.exe'], { encoding: 'utf8' })); } catch { /* ignore */ }
  check(collectorGone, 'the elevated collector exited after the pipe closed');
  exitCode = results.every(Boolean) ? 0 : 1;
} catch (e) {
  console.log(`  [FAIL] ${e.message}`);
} finally {
  try { cdp?.ws.close(); } catch { /* ignore */ }
  if (!exited) { try { app.kill(); } catch { /* ignore */ } }
  await sleep(1500);
  try { rmSync(sandbox, { recursive: true, force: true }); } catch { /* WebView2 may still hold files */ }
  console.log(`RESULT: ${exitCode === 0 ? 'PASS' : 'FAIL'} (${results.filter(Boolean).length}/${results.length} checks)`);
  process.exit(exitCode);
}
