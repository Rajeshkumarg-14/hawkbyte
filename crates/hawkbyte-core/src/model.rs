use std::net::IpAddr;

use serde::{Deserialize, Serialize};

use crate::error::{CoreError, Result};

/// Where a remote address lives. Only `Public` traffic counts toward quotas and app totals.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u8)]
pub enum Scope {
    Public = 0,
    Lan = 1,
    Loopback = 2,
}

impl Scope {
    pub fn of(ip: &IpAddr) -> Self {
        match ip {
            IpAddr::V4(v4) => {
                if v4.is_loopback() || v4.is_unspecified() {
                    Scope::Loopback
                } else if v4.is_private()
                    || v4.is_link_local()
                    || v4.is_broadcast()
                    || v4.is_multicast()
                {
                    Scope::Lan
                } else {
                    Scope::Public
                }
            }
            IpAddr::V6(v6) => {
                let seg = v6.segments();
                if v6.is_loopback() || v6.is_unspecified() {
                    Scope::Loopback
                } else if (seg[0] & 0xffc0) == 0xfe80 // link-local
                    || (seg[0] & 0xfe00) == 0xfc00 // unique local
                    || v6.is_multicast()
                {
                    Scope::Lan
                } else {
                    Scope::Public
                }
            }
        }
    }
}

/// One observation of traffic for a flow during one second (or any interval within one minute).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlowSample {
    pub app_path: String,
    pub app_name: String,
    pub remote_ip: IpAddr,
    /// 6 = TCP, 17 = UDP.
    pub proto: u8,
    pub remote_port: u16,
    /// Network profile name (for example the hotspot SSID) and kind ("wifi", "ethernet", ...).
    pub network_name: String,
    pub network_kind: String,
    pub tx: u64,
    pub rx: u64,
    /// Unix seconds, UTC.
    pub ts: i64,
}

/// Validated time range in unix seconds, `from < to`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Range {
    pub from: i64,
    pub to: i64,
}

impl Range {
    /// Largest span a query may cover: 400 days.
    pub const MAX_SPAN: i64 = 400 * 86_400;

    pub fn new(from: i64, to: i64) -> Result<Self> {
        if from < 0 || to < 0 {
            return Err(CoreError::Invalid("range must be non-negative"));
        }
        if from >= to {
            return Err(CoreError::Invalid("range start must be before end"));
        }
        if to - from > Self::MAX_SPAN {
            return Err(CoreError::RangeTooLarge {
                max_secs: Self::MAX_SPAN,
            });
        }
        Ok(Self { from, to })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Bucket {
    Hour,
    Day,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AppUsage {
    pub app_id: i64,
    pub name: String,
    pub path: String,
    pub tx: i64,
    pub rx: i64,
}

/// A network the machine has been connected to (for example a hotspot SSID).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NetworkInfo {
    pub network_id: i64,
    pub name: String,
    pub kind: String,
}

/// Public bytes per network (wifi-wise breakdown).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NetworkUsage {
    pub network_id: i64,
    pub name: String,
    pub kind: String,
    pub tx: i64,
    pub rx: i64,
    /// Number of distinct apps that used this network in the range.
    pub apps: i64,
}

/// Public bytes of one app on one network (app x wifi matrix cell).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AppNetworkUsage {
    pub app_id: i64,
    pub app_name: String,
    pub network_id: i64,
    pub network_name: String,
    pub tx: i64,
    pub rx: i64,
}

/// One flow's active span inside a range (a bar in the waterfall view).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SpanRow {
    pub flow_id: i64,
    pub app_id: i64,
    pub app_name: String,
    pub remote_ip: String,
    pub remote_port: u16,
    pub proto: u8,
    /// First and last minute (unix seconds, UTC) with traffic inside the range.
    pub start_ts: i64,
    pub end_ts: i64,
    pub tx: i64,
    pub rx: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TimelinePoint {
    /// Bucket start, unix seconds UTC.
    pub ts: i64,
    pub tx: i64,
    pub rx: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FlowRow {
    pub flow_id: i64,
    pub remote_ip: String,
    pub remote_port: u16,
    pub proto: u8,
    pub scope: u8,
    pub asn: Option<i64>,
    pub country: Option<String>,
    pub org: Option<String>,
    pub first_ts: i64,
    pub last_ts: i64,
    pub tx: i64,
    pub rx: i64,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{Ipv4Addr, Ipv6Addr};

    #[test]
    fn scope_v4() {
        assert_eq!(
            Scope::of(&IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1))),
            Scope::Loopback
        );
        assert_eq!(
            Scope::of(&IpAddr::V4(Ipv4Addr::new(0, 0, 0, 0))),
            Scope::Loopback
        );
        assert_eq!(
            Scope::of(&IpAddr::V4(Ipv4Addr::new(10, 1, 2, 3))),
            Scope::Lan
        );
        assert_eq!(
            Scope::of(&IpAddr::V4(Ipv4Addr::new(192, 168, 0, 5))),
            Scope::Lan
        );
        assert_eq!(
            Scope::of(&IpAddr::V4(Ipv4Addr::new(169, 254, 1, 1))),
            Scope::Lan
        );
        assert_eq!(
            Scope::of(&IpAddr::V4(Ipv4Addr::new(224, 0, 0, 251))),
            Scope::Lan
        );
        assert_eq!(
            Scope::of(&IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1))),
            Scope::Public
        );
    }

    #[test]
    fn scope_v6() {
        assert_eq!(Scope::of(&IpAddr::V6(Ipv6Addr::LOCALHOST)), Scope::Loopback);
        assert_eq!(Scope::of(&"fe80::1".parse().unwrap()), Scope::Lan);
        assert_eq!(Scope::of(&"fd12:3456::1".parse().unwrap()), Scope::Lan);
        assert_eq!(Scope::of(&"ff02::1".parse().unwrap()), Scope::Lan);
        assert_eq!(
            Scope::of(&"2606:4700::1111".parse().unwrap()),
            Scope::Public
        );
    }

    #[test]
    fn range_validation() {
        assert!(Range::new(10, 20).is_ok());
        assert!(Range::new(20, 20).is_err());
        assert!(Range::new(30, 20).is_err());
        assert!(Range::new(-1, 20).is_err());
        assert!(matches!(
            Range::new(0, Range::MAX_SPAN + 1),
            Err(CoreError::RangeTooLarge { .. })
        ));
        assert!(Range::new(0, Range::MAX_SPAN).is_ok());
    }

    #[test]
    fn range_rejects_unknown_json_fields() {
        let ok: std::result::Result<Range, _> = serde_json::from_str(r#"{"from":1,"to":2}"#);
        assert!(ok.is_ok());
        let bad: std::result::Result<Range, _> = serde_json::from_str(r#"{"from":1,"to":2,"x":3}"#);
        assert!(bad.is_err());
    }
}
