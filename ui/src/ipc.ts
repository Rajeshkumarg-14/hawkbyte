// Typed wrappers over the Tauri command allowlist. In the shipped app every call goes to Rust,
// which validates arguments again. The browser mock exists only in the `preview` build.
import { invoke } from '@tauri-apps/api/core';
import { mockInvoke } from './mock.ts';
import type {
  AppNetworkUsage,
  AppUsage,
  Bucket,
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
  LiveView,
  Today,
} from './types.ts';

declare const __PREVIEW__: boolean;

const inTauri = typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;

export class IpcError extends Error {
  constructor(message: string) {
    super(message);
    this.name = 'IpcError';
  }
}

async function call<T>(cmd: string, args: Record<string, unknown> = {}): Promise<T> {
  try {
    if (__PREVIEW__ && !inTauri) return (await mockInvoke(cmd, args)) as T;
    return await invoke<T>(cmd, { args });
  } catch (e) {
    // Rust returns a short, safe message string; never show raw objects.
    throw new IpcError(typeof e === 'string' ? e : e instanceof Error ? e.message : 'Request failed');
  }
}

export const ipc = {
  status: () => call<Status>('get_status'),
  live: () => call<LiveView>('get_live'),
  today: () => call<Today>('get_today'),
  networks: () => call<NetworkInfo[]>('list_networks'),
  usageByApp: (range: Range, networkId?: number, limit = 200) =>
    call<AppUsage[]>('usage_by_app', { range, network_id: networkId ?? null, limit }),
  usageByNetwork: (range: Range) => call<NetworkUsage[]>('usage_by_network', { range }),
  matrix: (range: Range, limit = 500) => call<AppNetworkUsage[]>('app_network_matrix', { range, limit }),
  timeline: (range: Range, bucket: Bucket, appId?: number, networkId?: number) =>
    call<TimelinePoint[]>('timeline', { range, bucket, app_id: appId ?? null, network_id: networkId ?? null }),
  flows: (appId: number, range: Range, limit = 1000, offset = 0) =>
    call<FlowRow[]>('flows_for_app', { app_id: appId, range, limit, offset }),
  flowSamples: (flowId: number, range: Range) =>
    call<TimelinePoint[]>('flow_samples', { flow_id: flowId, range }),
  spans: (range: Range, appId?: number, limit = 2000) =>
    call<SpanRow[]>('flow_spans', { range, app_id: appId ?? null, limit }),
  settings: () => call<Settings>('get_settings'),
  setStartWithWindows: (enabled: boolean) => call<Settings>('set_start_with_windows', { enabled }),
  budget: () => call<BudgetView>('get_budget'),
  setBudget: (b: BudgetInput | null) => call<BudgetView>('set_budget', { budget: b }),
  startCapture: () => call<Status>('start_capture'),
  stopCapture: () => call<Status>('stop_capture'),
  exportData: (kind: 'csv' | 'json', range: Range) => call<string>('export_data', { kind, range }),
};
