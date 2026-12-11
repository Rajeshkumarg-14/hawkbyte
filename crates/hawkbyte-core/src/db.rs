//! SQLite store: schema, write-time rollups, queries and pruning.
//!
//! One `Store` owns the connection and must be used from a single thread (the writer thread).
//! Readers open their own read-only connection with [`Store::open_readonly`].
//!
//! Counting rules:
//! * Loopback traffic is dropped at ingest.
//! * LAN traffic is kept per flow (`flow_minute`) but excluded from app totals and quotas.
//! * `app_hour` / `app_day` / `iface_minute` hold public traffic only.

use std::collections::HashMap;
use std::net::IpAddr;
use std::path::Path;

use rusqlite::{params, Connection, OpenFlags, OptionalExtension, Transaction};

use crate::error::{CoreError, Result};
use crate::model::{
    AppNetworkUsage, AppUsage, Bucket, FlowRow, FlowSample, NetworkInfo, NetworkUsage, Range,
    Scope, SpanRow, TimelinePoint,
};
use crate::timeutil::local_day;

pub const SCHEMA_VERSION: i64 = 1;
/// Upper bound on samples per `ingest` call (defence against a runaway producer).
pub const MAX_BATCH: usize = 200_000;
const CACHE_LIMIT: usize = 100_000;

const SCHEMA: &str = "
CREATE TABLE apps(
  id INTEGER PRIMARY KEY, path TEXT NOT NULL UNIQUE, name TEXT NOT NULL,
  first_seen INTEGER NOT NULL, is_system INTEGER NOT NULL DEFAULT 0);
CREATE TABLE networks(
  id INTEGER PRIMARY KEY, profile_name TEXT NOT NULL, kind TEXT NOT NULL,
  metered INTEGER NOT NULL DEFAULT 0, UNIQUE(profile_name, kind));
CREATE TABLE remotes(
  id INTEGER PRIMARY KEY, ip BLOB NOT NULL UNIQUE, scope INTEGER NOT NULL,
  asn INTEGER, country TEXT, org TEXT, hostname TEXT);
CREATE TABLE flows(
  id INTEGER PRIMARY KEY,
  app_id INTEGER NOT NULL REFERENCES apps(id) ON DELETE CASCADE,
  remote_id INTEGER NOT NULL REFERENCES remotes(id) ON DELETE CASCADE,
  network_id INTEGER NOT NULL REFERENCES networks(id) ON DELETE CASCADE,
  proto INTEGER NOT NULL, rport INTEGER NOT NULL,
  first_ts INTEGER NOT NULL, last_ts INTEGER NOT NULL,
  UNIQUE(app_id, remote_id, network_id, proto, rport));
CREATE INDEX flows_app_last ON flows(app_id, last_ts);
CREATE INDEX flows_remote ON flows(remote_id);
CREATE TABLE flow_minute(
  flow_id INTEGER NOT NULL REFERENCES flows(id) ON DELETE CASCADE,
  ts_min INTEGER NOT NULL, tx INTEGER NOT NULL, rx INTEGER NOT NULL,
  PRIMARY KEY(flow_id, ts_min)) WITHOUT ROWID;
CREATE TABLE app_hour(
  app_id INTEGER NOT NULL REFERENCES apps(id) ON DELETE CASCADE,
  network_id INTEGER NOT NULL REFERENCES networks(id) ON DELETE CASCADE,
  hour INTEGER NOT NULL, tx INTEGER NOT NULL, rx INTEGER NOT NULL,
  PRIMARY KEY(app_id, network_id, hour)) WITHOUT ROWID;
CREATE INDEX app_hour_hour ON app_hour(hour);
CREATE TABLE app_day(
  app_id INTEGER NOT NULL REFERENCES apps(id) ON DELETE CASCADE,
  network_id INTEGER NOT NULL REFERENCES networks(id) ON DELETE CASCADE,
  day INTEGER NOT NULL, tx INTEGER NOT NULL, rx INTEGER NOT NULL,
  PRIMARY KEY(app_id, network_id, day)) WITHOUT ROWID;
CREATE INDEX app_day_day ON app_day(day);
CREATE TABLE iface_minute(
  network_id INTEGER NOT NULL REFERENCES networks(id) ON DELETE CASCADE,
  ts_min INTEGER NOT NULL, tx INTEGER NOT NULL, rx INTEGER NOT NULL,
  PRIMARY KEY(network_id, ts_min)) WITHOUT ROWID;
CREATE TABLE budgets(
  id INTEGER PRIMARY KEY,
  network_id INTEGER REFERENCES networks(id) ON DELETE CASCADE,
  period TEXT NOT NULL CHECK(period IN ('day','week','month')),
  cap_bytes INTEGER NOT NULL CHECK(cap_bytes > 0),
  reset_day INTEGER NOT NULL DEFAULT 1 CHECK(reset_day BETWEEN 1 AND 28),
  warn_pcts TEXT NOT NULL DEFAULT '50,80,100');
CREATE TABLE alerts(
  id INTEGER PRIMARY KEY, ts INTEGER NOT NULL, kind TEXT NOT NULL,
  app_id INTEGER REFERENCES apps(id) ON DELETE SET NULL,
  dedupe_key TEXT NOT NULL UNIQUE, detail TEXT NOT NULL, acked INTEGER NOT NULL DEFAULT 0);
CREATE INDEX alerts_ts ON alerts(ts);
CREATE TABLE settings(key TEXT PRIMARY KEY, value TEXT NOT NULL) WITHOUT ROWID;
";

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct IngestStats {
    pub stored: usize,
    pub skipped_loopback: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Retention {
    pub minute_days: i64,
    pub hour_days: i64,
    pub alert_days: i64,
}

impl Default for Retention {
    fn default() -> Self {
        Self {
            minute_days: 14,
            hour_days: 90,
            alert_days: 90,
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct PruneStats {
    pub minute_rows: usize,
    pub hour_rows: usize,
    pub flows: usize,
    pub alerts: usize,
}

pub struct Store {
    conn: Connection,
    apps: HashMap<String, i64>,
    remotes: HashMap<Vec<u8>, i64>,
    networks: HashMap<(String, String), i64>,
    flows: HashMap<(i64, i64, i64, u8, u16), i64>,
}

fn ip_blob(ip: &IpAddr) -> Vec<u8> {
    match ip {
        IpAddr::V4(v) => v.octets().to_vec(),
        IpAddr::V6(v) => v.octets().to_vec(),
    }
}

fn clamp_i64(v: u64) -> i64 {
    i64::try_from(v).unwrap_or(i64::MAX)
}

impl Store {
    /// Open (creating and migrating if needed) the writer connection.
    pub fn open(path: &Path) -> Result<Self> {
        let conn = Connection::open(path)?;
        Self::init(conn, true)
    }

    pub fn open_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?, false)
    }

    /// Read-only connection for query threads. The database must already exist.
    pub fn open_readonly(path: &Path) -> Result<Self> {
        let conn = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        Ok(Self::wrap(conn))
    }

    fn wrap(conn: Connection) -> Self {
        Self {
            conn,
            apps: HashMap::new(),
            remotes: HashMap::new(),
            networks: HashMap::new(),
            flows: HashMap::new(),
        }
    }

    fn init(conn: Connection, wal: bool) -> Result<Self> {
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        // auto_vacuum must be chosen before the first table exists.
        let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if version == 0 {
            conn.execute_batch("PRAGMA auto_vacuum=INCREMENTAL;")?;
        }
        if wal {
            let _mode: String = conn.query_row("PRAGMA journal_mode=WAL", [], |r| r.get(0))?;
        }
        conn.execute_batch("PRAGMA foreign_keys=ON; PRAGMA synchronous=NORMAL;")?;
        let mut me = Self::wrap(conn);
        me.migrate()?;
        Ok(me)
    }

    fn migrate(&mut self) -> Result<()> {
        let version: i64 = self
            .conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if version > SCHEMA_VERSION {
            return Err(CoreError::SchemaTooNew {
                found: version,
                supported: SCHEMA_VERSION,
            });
        }
        if version < 1 {
            let tx = self.conn.transaction()?;
            tx.execute_batch(SCHEMA)?;
            tx.execute_batch(&format!("PRAGMA user_version={SCHEMA_VERSION};"))?;
            tx.commit()?;
        }
        Ok(())
    }

    pub fn schema_version(&self) -> Result<i64> {
        Ok(self
            .conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))?)
    }

    // ---------------------------------------------------------------- ingest

    /// Forget cached row ids. Required after a failed write: the transaction rolled back, so ids
    /// cached while it ran may point at rows that no longer exist.
    fn clear_caches(&mut self) {
        self.apps.clear();
        self.remotes.clear();
        self.networks.clear();
        self.flows.clear();
    }

    /// Fold the write-ahead log back into the main database file and shrink it.
    pub fn checkpoint(&self) -> Result<()> {
        self.conn
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
        Ok(())
    }

    /// Store a batch in one transaction, updating minute, hour and day rollups.
    pub fn ingest(&mut self, samples: &[FlowSample], tz_offset_secs: i64) -> Result<IngestStats> {
        let result = self.ingest_inner(samples, tz_offset_secs);
        if result.is_err() {
            self.clear_caches();
        }
        result
    }

    fn ingest_inner(&mut self, samples: &[FlowSample], tz_offset_secs: i64) -> Result<IngestStats> {
        if samples.len() > MAX_BATCH {
            return Err(CoreError::Invalid("batch too large"));
        }
        if self.apps.len() > CACHE_LIMIT
            || self.remotes.len() > CACHE_LIMIT
            || self.flows.len() > CACHE_LIMIT
        {
            self.apps.clear();
            self.remotes.clear();
            self.networks.clear();
            self.flows.clear();
        }
        let mut stats = IngestStats::default();
        let tx = self.conn.transaction()?;
        for s in samples {
            if s.ts < 0 {
                return Err(CoreError::Invalid("negative timestamp"));
            }
            let scope = Scope::of(&s.remote_ip);
            if scope == Scope::Loopback {
                stats.skipped_loopback += 1;
                continue;
            }
            let app_id = app_id(&tx, &mut self.apps, &s.app_path, &s.app_name, s.ts)?;
            let net_id = network_id(&tx, &mut self.networks, &s.network_name, &s.network_kind)?;
            let remote_id = remote_id(&tx, &mut self.remotes, &s.remote_ip, scope)?;
            let flow_id = flow_id(&tx, &mut self.flows, app_id, remote_id, net_id, s, s.ts)?;
            let (txb, rxb) = (clamp_i64(s.tx), clamp_i64(s.rx));
            tx.prepare_cached(
                "INSERT INTO flow_minute(flow_id,ts_min,tx,rx) VALUES(?1,?2,?3,?4)
                 ON CONFLICT(flow_id,ts_min) DO UPDATE SET tx=tx+excluded.tx, rx=rx+excluded.rx",
            )?
            .execute(params![flow_id, s.ts / 60, txb, rxb])?;
            if scope == Scope::Public {
                tx.prepare_cached(
                    "INSERT INTO app_hour(app_id,network_id,hour,tx,rx) VALUES(?1,?2,?3,?4,?5)
                     ON CONFLICT(app_id,network_id,hour) DO UPDATE SET tx=tx+excluded.tx, rx=rx+excluded.rx",
                )?
                .execute(params![app_id, net_id, s.ts / 3600, txb, rxb])?;
                tx.prepare_cached(
                    "INSERT INTO app_day(app_id,network_id,day,tx,rx) VALUES(?1,?2,?3,?4,?5)
                     ON CONFLICT(app_id,network_id,day) DO UPDATE SET tx=tx+excluded.tx, rx=rx+excluded.rx",
                )?
                .execute(params![app_id, net_id, local_day(s.ts, tz_offset_secs), txb, rxb])?;
            }
            stats.stored += 1;
        }
        tx.commit()?;
        Ok(stats)
    }

    /// Adapter-level bytes for one minute. Works without admin; the quota is computed from it.
    pub fn record_iface(
        &mut self,
        name: &str,
        kind: &str,
        ts: i64,
        tx_b: u64,
        rx_b: u64,
    ) -> Result<()> {
        let result = self.record_iface_inner(name, kind, ts, tx_b, rx_b);
        if result.is_err() {
            self.clear_caches();
        }
        result
    }

    fn record_iface_inner(
        &mut self,
        name: &str,
        kind: &str,
        ts: i64,
        tx_b: u64,
        rx_b: u64,
    ) -> Result<()> {
        if ts < 0 {
            return Err(CoreError::Invalid("negative timestamp"));
        }
        let t = self.conn.transaction()?;
        let net = network_id(&t, &mut self.networks, name, kind)?;
        t.prepare_cached(
            "INSERT INTO iface_minute(network_id,ts_min,tx,rx) VALUES(?1,?2,?3,?4)
             ON CONFLICT(network_id,ts_min) DO UPDATE SET tx=tx+excluded.tx, rx=rx+excluded.rx",
        )?
        .execute(params![net, ts / 60, clamp_i64(tx_b), clamp_i64(rx_b)])?;
        t.commit()?;
        Ok(())
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        if key.is_empty() || key.len() > 64 || value.len() > 4096 {
            return Err(CoreError::Invalid("setting key or value out of bounds"));
        }
        self.conn.execute(
            "INSERT INTO settings(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    pub fn get_setting(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row(
                "SELECT value FROM settings WHERE key=?1",
                params![key],
                |r| r.get(0),
            )
            .optional()?)
    }

    // ---------------------------------------------------------------- queries

    /// Public bytes per app in a range (all networks), largest first.
    pub fn usage_by_app(&self, r: Range, limit: u32) -> Result<Vec<AppUsage>> {
        self.usage_by_app_on(r, None, limit)
    }

    /// App-wise breakdown, optionally restricted to one network (wifi).
    pub fn usage_by_app_on(
        &self,
        r: Range,
        network_id: Option<i64>,
        limit: u32,
    ) -> Result<Vec<AppUsage>> {
        let limit = i64::from(limit.clamp(1, 1000));
        let net = network_id.unwrap_or(-1);
        if network_id.is_some_and(|n| n <= 0) {
            return Err(CoreError::Invalid("network id must be positive"));
        }
        let mut st = self.conn.prepare_cached(
            "SELECT a.id,a.name,a.path,SUM(h.tx),SUM(h.rx) FROM app_hour h JOIN apps a ON a.id=h.app_id
             WHERE h.hour>=?1 AND h.hour<=?2 AND (?4=-1 OR h.network_id=?4)
             GROUP BY a.id ORDER BY SUM(h.tx)+SUM(h.rx) DESC LIMIT ?3",
        )?;
        let rows = st.query_map(
            params![r.from / 3600, (r.to - 1) / 3600, limit, net],
            |row| {
                Ok(AppUsage {
                    app_id: row.get(0)?,
                    name: row.get(1)?,
                    path: row.get(2)?,
                    tx: row.get(3)?,
                    rx: row.get(4)?,
                })
            },
        )?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
    }

    /// Wifi-wise breakdown: public bytes per network in a range, largest first.
    pub fn usage_by_network(&self, r: Range) -> Result<Vec<NetworkUsage>> {
        let mut st = self.conn.prepare_cached(
            "SELECT n.id,n.profile_name,n.kind,SUM(h.tx),SUM(h.rx),COUNT(DISTINCT h.app_id)
             FROM app_hour h JOIN networks n ON n.id=h.network_id
             WHERE h.hour>=?1 AND h.hour<=?2
             GROUP BY n.id ORDER BY SUM(h.tx)+SUM(h.rx) DESC",
        )?;
        let rows = st.query_map(params![r.from / 3600, (r.to - 1) / 3600], |row| {
            Ok(NetworkUsage {
                network_id: row.get(0)?,
                name: row.get(1)?,
                kind: row.get(2)?,
                tx: row.get(3)?,
                rx: row.get(4)?,
                apps: row.get(5)?,
            })
        })?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
    }

    /// Which app used which network: one row per (app, network), largest first.
    pub fn app_network_matrix(&self, r: Range, limit: u32) -> Result<Vec<AppNetworkUsage>> {
        let limit = i64::from(limit.clamp(1, 5000));
        let mut st = self.conn.prepare_cached(
            "SELECT a.id,a.name,n.id,n.profile_name,SUM(h.tx),SUM(h.rx)
             FROM app_hour h JOIN apps a ON a.id=h.app_id JOIN networks n ON n.id=h.network_id
             WHERE h.hour>=?1 AND h.hour<=?2
             GROUP BY a.id,n.id ORDER BY SUM(h.tx)+SUM(h.rx) DESC LIMIT ?3",
        )?;
        let rows = st.query_map(params![r.from / 3600, (r.to - 1) / 3600, limit], |row| {
            Ok(AppNetworkUsage {
                app_id: row.get(0)?,
                app_name: row.get(1)?,
                network_id: row.get(2)?,
                network_name: row.get(3)?,
                tx: row.get(4)?,
                rx: row.get(5)?,
            })
        })?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
    }

    /// Every network seen so far (for filter dropdowns).
    pub fn networks(&self) -> Result<Vec<NetworkInfo>> {
        let mut st = self
            .conn
            .prepare_cached("SELECT id,profile_name,kind FROM networks ORDER BY profile_name")?;
        let rows = st.query_map([], |row| {
            Ok(NetworkInfo {
                network_id: row.get(0)?,
                name: row.get(1)?,
                kind: row.get(2)?,
            })
        })?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
    }

    /// Timeline of public bytes, optionally for a single app (all networks).
    pub fn timeline(
        &self,
        r: Range,
        bucket: Bucket,
        app_id: Option<i64>,
        tz_offset_secs: i64,
    ) -> Result<Vec<TimelinePoint>> {
        self.timeline_on(r, bucket, app_id, None, tz_offset_secs)
    }

    /// Timeline filtered by app and/or network.
    pub fn timeline_on(
        &self,
        r: Range,
        bucket: Bucket,
        app_id: Option<i64>,
        network_id: Option<i64>,
        tz_offset_secs: i64,
    ) -> Result<Vec<TimelinePoint>> {
        if app_id.is_some_and(|a| a <= 0) || network_id.is_some_and(|n| n <= 0) {
            return Err(CoreError::Invalid("ids must be positive"));
        }
        let app = app_id.unwrap_or(-1);
        let net = network_id.unwrap_or(-1);
        let (sql, lo, hi, mul, shift) = match bucket {
            Bucket::Hour => (
                "SELECT hour,SUM(tx),SUM(rx) FROM app_hour WHERE hour>=?1 AND hour<=?2 AND (?3=-1 OR app_id=?3) AND (?4=-1 OR network_id=?4) GROUP BY hour ORDER BY hour",
                r.from / 3600,
                (r.to - 1) / 3600,
                3600,
                0,
            ),
            Bucket::Day => (
                "SELECT day,SUM(tx),SUM(rx) FROM app_day WHERE day>=?1 AND day<=?2 AND (?3=-1 OR app_id=?3) AND (?4=-1 OR network_id=?4) GROUP BY day ORDER BY day",
                local_day(r.from, tz_offset_secs),
                local_day(r.to - 1, tz_offset_secs),
                86_400,
                -tz_offset_secs,
            ),
        };
        let mut st = self.conn.prepare_cached(sql)?;
        let rows = st.query_map(params![lo, hi, app, net], |row| {
            let k: i64 = row.get(0)?;
            Ok(TimelinePoint {
                ts: k * mul + shift,
                tx: row.get(1)?,
                rx: row.get(2)?,
            })
        })?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
    }

    /// Flows of one app (remote, bytes) in a range, largest first, paged.
    pub fn flows_for_app(
        &self,
        app_id: i64,
        r: Range,
        limit: u32,
        offset: u32,
    ) -> Result<Vec<FlowRow>> {
        if app_id <= 0 {
            return Err(CoreError::Invalid("app id must be positive"));
        }
        let limit = i64::from(limit.clamp(1, 1000));
        let mut st = self.conn.prepare_cached(
            "SELECT f.id,rm.ip,f.rport,f.proto,rm.scope,rm.asn,rm.country,rm.org,f.first_ts,f.last_ts,
                    SUM(m.tx),SUM(m.rx)
             FROM flows f JOIN remotes rm ON rm.id=f.remote_id JOIN flow_minute m ON m.flow_id=f.id
             WHERE f.app_id=?1 AND m.ts_min>=?2 AND m.ts_min<=?3
             GROUP BY f.id ORDER BY SUM(m.tx)+SUM(m.rx) DESC LIMIT ?4 OFFSET ?5",
        )?;
        let rows = st.query_map(
            params![
                app_id,
                r.from / 60,
                (r.to - 1) / 60,
                limit,
                i64::from(offset)
            ],
            |row| {
                let ip: Vec<u8> = row.get(1)?;
                Ok(FlowRow {
                    flow_id: row.get(0)?,
                    remote_ip: blob_to_string(&ip),
                    remote_port: row.get(2)?,
                    proto: row.get(3)?,
                    scope: row.get(4)?,
                    asn: row.get(5)?,
                    country: row.get(6)?,
                    org: row.get(7)?,
                    first_ts: row.get(8)?,
                    last_ts: row.get(9)?,
                    tx: row.get(10)?,
                    rx: row.get(11)?,
                })
            },
        )?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
    }

    /// Waterfall data: every flow's first and last active minute in the range, ordered by start.
    pub fn flow_spans(&self, r: Range, app_id: Option<i64>, limit: u32) -> Result<Vec<SpanRow>> {
        if app_id.is_some_and(|a| a <= 0) {
            return Err(CoreError::Invalid("app id must be positive"));
        }
        let app = app_id.unwrap_or(-1);
        let limit = i64::from(limit.clamp(1, 2000));
        let mut st = self.conn.prepare_cached(
            "SELECT f.id,a.id,a.name,rm.ip,f.rport,f.proto,MIN(m.ts_min),MAX(m.ts_min),SUM(m.tx),SUM(m.rx)
             FROM flow_minute m JOIN flows f ON f.id=m.flow_id JOIN apps a ON a.id=f.app_id
             JOIN remotes rm ON rm.id=f.remote_id
             WHERE m.ts_min>=?1 AND m.ts_min<=?2 AND (?3=-1 OR f.app_id=?3)
             GROUP BY f.id ORDER BY MIN(m.ts_min), f.id LIMIT ?4",
        )?;
        let rows = st.query_map(params![r.from / 60, (r.to - 1) / 60, app, limit], |row| {
            let ip: Vec<u8> = row.get(3)?;
            let (s, e): (i64, i64) = (row.get(6)?, row.get(7)?);
            Ok(SpanRow {
                flow_id: row.get(0)?,
                app_id: row.get(1)?,
                app_name: row.get(2)?,
                remote_ip: blob_to_string(&ip),
                remote_port: row.get(4)?,
                proto: row.get(5)?,
                start_ts: s * 60,
                end_ts: e * 60 + 60,
                tx: row.get(8)?,
                rx: row.get(9)?,
            })
        })?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
    }

    /// Per-minute bytes of one flow (the "raw events" drilldown level).
    pub fn flow_samples(&self, flow_id: i64, r: Range) -> Result<Vec<TimelinePoint>> {
        if flow_id <= 0 {
            return Err(CoreError::Invalid("flow id must be positive"));
        }
        let mut st = self.conn.prepare_cached(
            "SELECT ts_min,tx,rx FROM flow_minute WHERE flow_id=?1 AND ts_min>=?2 AND ts_min<=?3 ORDER BY ts_min",
        )?;
        let rows = st.query_map(params![flow_id, r.from / 60, (r.to - 1) / 60], |row| {
            let m: i64 = row.get(0)?;
            Ok(TimelinePoint {
                ts: m * 60,
                tx: row.get(1)?,
                rx: row.get(2)?,
            })
        })?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
    }

    /// Adapter bytes (public traffic as seen by the interface) in a range, for quota math.
    pub fn iface_total(&self, r: Range) -> Result<(i64, i64)> {
        let (t, x): (Option<i64>, Option<i64>) = self.conn.query_row(
            "SELECT SUM(tx),SUM(rx) FROM iface_minute WHERE ts_min>=?1 AND ts_min<=?2",
            params![r.from / 60, (r.to - 1) / 60],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        Ok((t.unwrap_or(0), x.unwrap_or(0)))
    }

    /// Hourly public bytes of one app for the last `hours` hours before `now_hour` (history for anomaly checks).
    pub fn app_hour_history(&self, app_id: i64, now_hour: i64, hours: i64) -> Result<Vec<u64>> {
        let mut st = self.conn.prepare_cached(
            "SELECT SUM(tx+rx) FROM app_hour WHERE app_id=?1 AND hour>=?2 AND hour<?3 GROUP BY hour",
        )?;
        let rows = st.query_map(params![app_id, now_hour - hours, now_hour], |row| {
            row.get::<_, i64>(0)
        })?;
        let mut out = Vec::new();
        for v in rows {
            out.push(u64::try_from(v?).unwrap_or(0));
        }
        Ok(out)
    }

    // ---------------------------------------------------------------- prune

    pub fn prune(&mut self, now_ts: i64, keep: Retention) -> Result<PruneStats> {
        if keep.minute_days < 1 || keep.hour_days < 1 || keep.alert_days < 1 {
            return Err(CoreError::Invalid("retention must be at least one day"));
        }
        let minute_cut = (now_ts - keep.minute_days * 86_400) / 60;
        let hour_cut = (now_ts - keep.hour_days * 86_400) / 3600;
        let alert_cut = now_ts - keep.alert_days * 86_400;
        let tx = self.conn.transaction()?;
        let minute_rows = tx.execute(
            "DELETE FROM flow_minute WHERE ts_min<?1",
            params![minute_cut],
        )? + tx.execute(
            "DELETE FROM iface_minute WHERE ts_min<?1",
            params![minute_cut],
        )?;
        let hour_rows = tx.execute("DELETE FROM app_hour WHERE hour<?1", params![hour_cut])?;
        let flows = tx.execute(
            "DELETE FROM flows WHERE id NOT IN (SELECT DISTINCT flow_id FROM flow_minute)",
            [],
        )?;
        let alerts = tx.execute("DELETE FROM alerts WHERE ts<?1", params![alert_cut])?;
        tx.commit()?;
        self.flows.clear(); // cached ids may have been deleted
        self.conn.execute_batch("PRAGMA incremental_vacuum;")?;
        Ok(PruneStats {
            minute_rows,
            hour_rows,
            flows,
            alerts,
        })
    }

    pub fn count(&self, table: &'static str) -> Result<i64> {
        const ALLOWED: [&str; 7] = [
            "apps",
            "remotes",
            "flows",
            "flow_minute",
            "app_hour",
            "app_day",
            "iface_minute",
        ];
        if !ALLOWED.contains(&table) {
            return Err(CoreError::Invalid("unknown table"));
        }
        Ok(self
            .conn
            .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))?)
    }

    pub fn connection(&self) -> &Connection {
        &self.conn
    }
}

fn blob_to_string(b: &[u8]) -> String {
    match b.len() {
        4 => {
            let mut a = [0u8; 4];
            a.copy_from_slice(b);
            IpAddr::from(a).to_string()
        }
        16 => {
            let mut a = [0u8; 16];
            a.copy_from_slice(b);
            IpAddr::from(a).to_string()
        }
        _ => String::from("?"),
    }
}

fn app_id(
    tx: &Transaction<'_>,
    cache: &mut HashMap<String, i64>,
    path: &str,
    name: &str,
    ts: i64,
) -> Result<i64> {
    if path.is_empty() || path.len() > 1024 || name.len() > 256 {
        return Err(CoreError::Invalid("app path or name out of bounds"));
    }
    if let Some(id) = cache.get(path) {
        return Ok(*id);
    }
    let id: i64 = tx.query_row(
        "INSERT INTO apps(path,name,first_seen) VALUES(?1,?2,?3)
         ON CONFLICT(path) DO UPDATE SET name=excluded.name RETURNING id",
        params![path, name, ts],
        |r| r.get(0),
    )?;
    cache.insert(path.to_owned(), id);
    Ok(id)
}

fn network_id(
    tx: &Transaction<'_>,
    cache: &mut HashMap<(String, String), i64>,
    name: &str,
    kind: &str,
) -> Result<i64> {
    if name.len() > 128 || kind.len() > 32 {
        return Err(CoreError::Invalid("network name or kind out of bounds"));
    }
    let key = (name.to_owned(), kind.to_owned());
    if let Some(id) = cache.get(&key) {
        return Ok(*id);
    }
    let id: i64 = tx.query_row(
        "INSERT INTO networks(profile_name,kind) VALUES(?1,?2)
         ON CONFLICT(profile_name,kind) DO UPDATE SET kind=excluded.kind RETURNING id",
        params![name, kind],
        |r| r.get(0),
    )?;
    cache.insert(key, id);
    Ok(id)
}

fn remote_id(
    tx: &Transaction<'_>,
    cache: &mut HashMap<Vec<u8>, i64>,
    ip: &IpAddr,
    scope: Scope,
) -> Result<i64> {
    let blob = ip_blob(ip);
    if let Some(id) = cache.get(&blob) {
        return Ok(*id);
    }
    let id: i64 = tx.query_row(
        "INSERT INTO remotes(ip,scope) VALUES(?1,?2) ON CONFLICT(ip) DO UPDATE SET scope=excluded.scope RETURNING id",
        params![blob, scope as u8],
        |r| r.get(0),
    )?;
    cache.insert(blob, id);
    Ok(id)
}

fn flow_id(
    tx: &Transaction<'_>,
    cache: &mut HashMap<(i64, i64, i64, u8, u16), i64>,
    app: i64,
    remote: i64,
    net: i64,
    s: &FlowSample,
    ts: i64,
) -> Result<i64> {
    let key = (app, remote, net, s.proto, s.remote_port);
    if let Some(id) = cache.get(&key) {
        tx.prepare_cached(
            "UPDATE flows SET last_ts=MAX(last_ts,?2), first_ts=MIN(first_ts,?2) WHERE id=?1",
        )?
        .execute(params![id, ts])?;
        return Ok(*id);
    }
    let id: i64 = tx.query_row(
        "INSERT INTO flows(app_id,remote_id,network_id,proto,rport,first_ts,last_ts) VALUES(?1,?2,?3,?4,?5,?6,?6)
         ON CONFLICT(app_id,remote_id,network_id,proto,rport)
         DO UPDATE SET last_ts=MAX(last_ts,excluded.last_ts), first_ts=MIN(first_ts,excluded.first_ts)
         RETURNING id",
        params![app, remote, net, s.proto, s.remote_port, ts],
        |r| r.get(0),
    )?;
    cache.insert(key, id);
    Ok(id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeutil::days_from_civil;
    use std::net::Ipv4Addr;

    const T0: i64 = 1_790_000_000; // fixed base time, divisible concerns handled per test

    fn sample(app: &str, ip: [u8; 4], port: u16, tx: u64, rx: u64, ts: i64) -> FlowSample {
        FlowSample {
            app_path: format!("C:\\apps\\{app}.exe"),
            app_name: app.to_owned(),
            remote_ip: IpAddr::V4(Ipv4Addr::from(ip)),
            proto: 6,
            remote_port: port,
            network_name: "RK hotspot".into(),
            network_kind: "wifi".into(),
            tx,
            rx,
            ts,
        }
    }

    #[test]
    fn fresh_db_has_schema_version() {
        let s = Store::open_memory().unwrap();
        assert_eq!(s.schema_version().unwrap(), SCHEMA_VERSION);
    }

    #[test]
    fn rejects_newer_schema() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("PRAGMA user_version=99;").unwrap();
        assert!(matches!(
            Store::init(conn, false),
            Err(CoreError::SchemaTooNew { found: 99, .. })
        ));
    }

    #[test]
    fn ingest_rolls_up_minute_hour_day() {
        let mut s = Store::open_memory().unwrap();
        let a = sample("chrome", [1, 1, 1, 1], 443, 100, 1000, T0);
        let b = sample("chrome", [1, 1, 1, 1], 443, 50, 500, T0 + 5); // same minute
        let c = sample("edge", [8, 8, 8, 8], 443, 10, 20, T0 + 3600); // next hour
        let st = s.ingest(&[a, b, c], 0).unwrap();
        assert_eq!(st.stored, 3);
        assert_eq!(s.count("apps").unwrap(), 2);
        assert_eq!(s.count("flows").unwrap(), 2);
        let r = Range::new(T0 - 3600, T0 + 7200).unwrap();
        let u = s.usage_by_app(r, 10).unwrap();
        assert_eq!(u[0].name, "chrome");
        assert_eq!((u[0].tx, u[0].rx), (150, 1500));
        assert_eq!((u[1].tx, u[1].rx), (10, 20));
        let hours = s.timeline(r, Bucket::Hour, None, 0).unwrap();
        assert_eq!(hours.len(), 2);
        let days = s.timeline(r, Bucket::Day, None, 0).unwrap();
        assert_eq!(days.iter().map(|p| p.tx).sum::<i64>(), 160);
    }

    #[test]
    fn same_minute_updates_one_row() {
        let mut s = Store::open_memory().unwrap();
        let base = (T0 / 60) * 60;
        let v: Vec<_> = (0..30)
            .map(|i| sample("x", [9, 9, 9, 9], 80, 1, 2, base + i))
            .collect();
        s.ingest(&v, 0).unwrap();
        assert_eq!(s.count("flow_minute").unwrap(), 1);
        let r = Range::new(base, base + 60).unwrap();
        let apps = s.usage_by_app(r, 5).unwrap();
        assert_eq!((apps[0].tx, apps[0].rx), (30, 60));
    }

    #[test]
    fn loopback_dropped_and_lan_excluded_from_totals() {
        let mut s = Store::open_memory().unwrap();
        let lo = sample("dev", [127, 0, 0, 1], 3000, 999, 999, T0);
        let lan = sample("dev", [192, 168, 1, 9], 445, 500, 500, T0);
        let net = sample("dev", [1, 1, 1, 1], 443, 7, 9, T0);
        let st = s.ingest(&[lo, lan, net], 0).unwrap();
        assert_eq!(st.skipped_loopback, 1);
        assert_eq!(st.stored, 2);
        let r = Range::new(T0 - 60, T0 + 60).unwrap();
        let u = s.usage_by_app(r, 5).unwrap();
        assert_eq!(
            (u[0].tx, u[0].rx),
            (7, 9),
            "LAN must not count toward app totals"
        );
        let flows = s.flows_for_app(u[0].app_id, r, 10, 0).unwrap();
        assert_eq!(flows.len(), 2, "LAN flow is still visible in drilldown");
        assert!(flows.iter().any(|f| f.scope == 1));
    }

    #[test]
    fn drilldown_app_to_flow_to_samples() {
        let mut s = Store::open_memory().unwrap();
        let base = (T0 / 60) * 60;
        let v = vec![
            sample("chrome", [1, 1, 1, 1], 443, 10, 100, base),
            sample("chrome", [1, 1, 1, 1], 443, 10, 100, base + 120),
            sample("chrome", [2, 2, 2, 2], 443, 1, 1, base),
        ];
        s.ingest(&v, 0).unwrap();
        let r = Range::new(base, base + 600).unwrap();
        let app = s.usage_by_app(r, 5).unwrap()[0].app_id;
        let flows = s.flows_for_app(app, r, 10, 0).unwrap();
        assert_eq!(flows[0].remote_ip, "1.1.1.1");
        assert_eq!((flows[0].tx, flows[0].rx), (20, 200));
        let pts = s.flow_samples(flows[0].flow_id, r).unwrap();
        assert_eq!(pts.len(), 2);
        assert_eq!(pts[0].ts, base);
        assert_eq!(pts[1].ts, base + 120);
    }

    #[test]
    fn paging_and_invalid_ids() {
        let mut s = Store::open_memory().unwrap();
        let v: Vec<_> = (0..20)
            .map(|i| sample("a", [1, 1, 1, i + 1], 443, u64::from(i), 0, T0))
            .collect();
        s.ingest(&v, 0).unwrap();
        let r = Range::new(T0 - 60, T0 + 60).unwrap();
        let app = s.usage_by_app(r, 5).unwrap()[0].app_id;
        let p1 = s.flows_for_app(app, r, 8, 0).unwrap();
        let p2 = s.flows_for_app(app, r, 8, 8).unwrap();
        assert_eq!(p1.len(), 8);
        assert_eq!(p2.len(), 8);
        assert_ne!(p1[0].flow_id, p2[0].flow_id);
        assert!(s.flows_for_app(0, r, 1, 0).is_err());
        assert!(s.flow_samples(-3, r).is_err());
    }

    #[test]
    fn day_bucket_respects_timezone() {
        let mut s = Store::open_memory().unwrap();
        let ist = 19_800;
        // 2026-12-10 20:00 UTC = 2026-12-11 01:30 IST
        let ts = days_from_civil(2026, 12, 10) * 86_400 + 20 * 3600;
        s.ingest(&[sample("x", [1, 1, 1, 1], 443, 5, 5, ts)], ist)
            .unwrap();
        let r = Range::new(ts - 86_400, ts + 86_400).unwrap();
        let days = s.timeline(r, Bucket::Day, None, ist).unwrap();
        assert_eq!(days.len(), 1);
        // bucket start is local midnight of 2026-12-11 expressed in UTC
        assert_eq!(days[0].ts, days_from_civil(2026, 12, 11) * 86_400 - ist);
    }

    #[test]
    fn iface_totals_and_settings() {
        let mut s = Store::open_memory().unwrap();
        s.record_iface("RK hotspot", "wifi", T0, 10, 90).unwrap();
        s.record_iface("RK hotspot", "wifi", T0 + 30, 1, 1).unwrap(); // same minute accumulates
        s.record_iface("RK hotspot", "wifi", T0 + 120, 5, 5)
            .unwrap();
        let (t, r) = s
            .iface_total(Range::new(T0 - 60, T0 + 600).unwrap())
            .unwrap();
        assert_eq!((t, r), (16, 96));
        s.set_setting("start_with_windows", "true").unwrap();
        assert_eq!(
            s.get_setting("start_with_windows").unwrap().as_deref(),
            Some("true")
        );
        assert_eq!(s.get_setting("missing").unwrap(), None);
        assert!(s.set_setting("", "x").is_err());
    }

    #[test]
    fn prune_removes_old_rows_and_orphans() {
        let mut s = Store::open_memory().unwrap();
        let old = T0 - 30 * 86_400;
        s.ingest(
            &[
                sample("old", [3, 3, 3, 3], 443, 1, 1, old),
                sample("new", [4, 4, 4, 4], 443, 1, 1, T0),
            ],
            0,
        )
        .unwrap();
        let st = s.prune(T0, Retention::default()).unwrap();
        assert_eq!(st.minute_rows, 1);
        assert_eq!(st.flows, 1);
        assert_eq!(s.count("flows").unwrap(), 1);
        // hour rollup of the old row survives until hour retention (90 days)
        assert_eq!(s.count("app_hour").unwrap(), 2);
        assert!(s
            .prune(
                T0,
                Retention {
                    minute_days: 0,
                    ..Retention::default()
                }
            )
            .is_err());
        // cache must not hand out the deleted flow id after pruning
        s.ingest(&[sample("old", [3, 3, 3, 3], 443, 2, 2, T0)], 0)
            .unwrap();
        assert_eq!(s.count("flows").unwrap(), 2);
    }

    #[test]
    fn a_failed_batch_does_not_poison_the_id_caches() {
        // The first sample introduces a brand-new app and is cached while the transaction runs;
        // the second is invalid, so everything rolls back. A retry must not trust that cache.
        let mut s = Store::open_memory().unwrap();
        let good = sample("fresh", [1, 1, 1, 1], 443, 3, 4, T0);
        let mut bad = sample("x", [2, 2, 2, 2], 443, 1, 1, T0);
        bad.ts = -1;
        assert!(s.ingest(&[good.clone(), bad], 0).is_err());
        assert_eq!(s.count("apps").unwrap(), 0, "rolled back");
        s.ingest(&[good], 0)
            .expect("a retry after a rollback must succeed");
        let r = Range::new(T0 - 60, T0 + 60).unwrap();
        let u = s.usage_by_app(r, 5).unwrap();
        assert_eq!((u[0].name.as_str(), u[0].tx, u[0].rx), ("fresh", 3, 4));
    }

    #[test]
    fn a_failed_iface_write_also_clears_caches() {
        let mut s = Store::open_memory().unwrap();
        s.record_iface("net", "wifi", T0, 1, 1).unwrap();
        s.connection()
            .execute_batch("PRAGMA query_only=ON")
            .unwrap();
        assert!(s.record_iface("net", "wifi", T0, 1, 1).is_err());
        s.connection()
            .execute_batch("PRAGMA query_only=OFF")
            .unwrap();
        s.record_iface("net", "wifi", T0 + 60, 2, 2)
            .expect("works again once writable");
        assert_eq!(
            s.iface_total(Range::new(T0 - 60, T0 + 600).unwrap())
                .unwrap(),
            (3, 3)
        );
    }

    #[test]
    fn checkpoint_runs_on_file_and_memory_databases() {
        let dir = std::env::temp_dir().join(format!("hawkbyte-ckpt-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut s = Store::open(&dir.join("c.db")).unwrap();
        s.ingest(&[sample("a", [1, 1, 1, 1], 443, 1, 1, T0)], 0)
            .unwrap();
        s.checkpoint().unwrap();
        Store::open_memory().unwrap().checkpoint().unwrap();
        drop(s);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_bad_input() {
        let mut s = Store::open_memory().unwrap();
        let mut bad = sample("x", [1, 1, 1, 1], 443, 1, 1, T0);
        bad.ts = -5;
        assert!(s.ingest(&[bad], 0).is_err());
        let mut long = sample("x", [1, 1, 1, 1], 443, 1, 1, T0);
        long.app_path = "p".repeat(2000);
        assert!(s.ingest(&[long], 0).is_err());
        let mut empty = sample("x", [1, 1, 1, 1], 443, 1, 1, T0);
        empty.app_path.clear();
        assert!(s.ingest(&[empty], 0).is_err());
    }

    #[test]
    fn huge_counters_clamp_instead_of_overflowing() {
        let mut s = Store::open_memory().unwrap();
        s.ingest(&[sample("x", [1, 1, 1, 1], 443, u64::MAX, 0, T0)], 0)
            .unwrap();
        let u = s
            .usage_by_app(Range::new(T0 - 60, T0 + 60).unwrap(), 1)
            .unwrap();
        assert_eq!(u[0].tx, i64::MAX);
    }

    #[test]
    fn sql_injection_strings_are_data() {
        let mut s = Store::open_memory().unwrap();
        let mut x = sample("x", [1, 1, 1, 1], 443, 1, 1, T0);
        x.app_name = "'); DROP TABLE apps;--".into();
        s.ingest(&[x], 0).unwrap();
        assert_eq!(s.count("apps").unwrap(), 1);
        assert!(s.count("apps; DROP TABLE apps").is_err());
    }

    #[test]
    fn app_hour_history_returns_hourly_totals() {
        let mut s = Store::open_memory().unwrap();
        let base = (T0 / 3600) * 3600;
        let v: Vec<_> = (0..5)
            .map(|h| sample("x", [1, 1, 1, 1], 443, 100, 100, base + h * 3600))
            .collect();
        s.ingest(&v, 0).unwrap();
        let app = s
            .usage_by_app(Range::new(base, base + 5 * 3600).unwrap(), 1)
            .unwrap()[0]
            .app_id;
        let h = s.app_hour_history(app, base / 3600 + 5, 24).unwrap();
        assert_eq!(h.len(), 5);
        assert!(h.iter().all(|v| *v == 200));
    }

    #[test]
    fn large_seed_stays_consistent() {
        let mut s = Store::open_memory().unwrap();
        let base = (T0 / 60) * 60;
        let mut v = Vec::new();
        for i in 0..5_000u32 {
            let ip = [1, (i % 200) as u8, (i / 200) as u8, 1];
            v.push(sample(
                &format!("app{}", i % 25),
                ip,
                443,
                10,
                20,
                base + i64::from(i % 3600),
            ));
        }
        s.ingest(&v, 0).unwrap();
        let r = Range::new(base, base + 7200).unwrap();
        let total: i64 = s.usage_by_app(r, 1000).unwrap().iter().map(|a| a.tx).sum();
        assert_eq!(total, 5_000 * 10);
    }
}
