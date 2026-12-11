// Mirrors the Rust serde output of hawkbyte-core / the app commands (snake_case).

export interface Range {
  from: number;
  to: number;
}

export type Bucket = 'hour' | 'day';
export type Period = 'day' | 'week' | 'month';

export interface AppUsage {
  app_id: number;
  name: string;
  path: string;
  tx: number;
  rx: number;
}

export interface NetworkInfo {
  network_id: number;
  name: string;
  kind: string;
}

export interface NetworkUsage extends NetworkInfo {
  tx: number;
  rx: number;
  apps: number;
}

export interface AppNetworkUsage {
  app_id: number;
  app_name: string;
  network_id: number;
  network_name: string;
  tx: number;
  rx: number;
}

export interface TimelinePoint {
  ts: number;
  tx: number;
  rx: number;
}

export interface FlowRow {
  flow_id: number;
  remote_ip: string;
  remote_port: number;
  proto: number;
  scope: number;
  asn: number | null;
  country: string | null;
  org: string | null;
  first_ts: number;
  last_ts: number;
  tx: number;
  rx: number;
}

export interface SpanRow {
  flow_id: number;
  app_id: number;
  app_name: string;
  remote_ip: string;
  remote_port: number;
  proto: number;
  start_ts: number;
  end_ts: number;
  tx: number;
  rx: number;
}

export type CaptureState = 'off' | 'starting' | 'running' | 'declined' | 'error';

export interface ActiveNetwork {
  name: string;
  kind: string;
  metered: boolean;
}

export interface Status {
  version: string;
  capture: CaptureState;
  network: ActiveNetwork | null;
  beat: { parsed: number; dropped: number } | null;
  schema_version: number;
  /** False while saving to the database keeps failing. Data is held and retried, not lost. */
  storage_ok: boolean;
  /** One-time message, for example after a damaged history file was replaced. */
  notice: string | null;
}

export interface SpeedPoint {
  /** Unix seconds. */
  t: number;
  /** Bytes per second. */
  rx: number;
  tx: number;
}

export interface LiveApp {
  name: string;
  path: string;
  /** Average bytes per second over the last few seconds. */
  rx: number;
  tx: number;
}

export interface LiveView {
  rx: number;
  tx: number;
  history: SpeedPoint[];
  top: LiveApp[];
  capture: CaptureState;
  network: ActiveNetwork | null;
  window_secs: number;
}

export interface Today {
  tx: number;
  rx: number;
  /** Local midnight, unix seconds. */
  since: number;
}

export interface Settings {
  start_with_windows: boolean;
  /** True only if Windows would really run it (not switched off in Startup apps). */
  start_effective: boolean;
  minute_days: number;
  hour_days: number;
  geo_rows: number;
}

export interface BudgetInput {
  cap_bytes: number;
  period: Period;
  reset_day: number;
}

export interface BudgetView {
  budget: BudgetInput | null;
  used: number;
  period_start: number;
  period_end: number;
  percent: number;
  crossed: number | null;
  over: boolean;
}

export interface UsageArgs {
  range: Range;
  network_id?: number;
  limit?: number;
}
