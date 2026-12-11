//! Line protocol between the elevated collector and the app (one JSON object per line).
//!
//! The app treats every line as untrusted: lines are size-capped, unknown fields are rejected and
//! each value is range-checked before it can reach the database.

use std::net::IpAddr;

use serde::{Deserialize, Serialize};

use crate::error::{CoreError, Result};
use crate::model::FlowSample;

/// A line longer than this is a protocol violation.
pub const MAX_LINE_BYTES: usize = 2048;
const MAX_PATH_CHARS: usize = 1024;
/// Largest per-flow byte count one second can plausibly carry (100 Gbit/s for a second).
const MAX_BYTES_PER_MESSAGE: u64 = 12_500_000_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "k", rename_all = "snake_case", deny_unknown_fields)]
pub enum Message {
    /// Traffic of one flow during one second.
    Flow {
        t: i64,
        path: String,
        remote: String,
        proto: u8,
        rport: u16,
        tx: u64,
        rx: u64,
    },
    /// Collector health, sent about once a second.
    Beat { parsed: u64, dropped: u64 },
}

impl Message {
    pub fn to_line(&self) -> Result<String> {
        let mut s =
            serde_json::to_string(self).map_err(|_| CoreError::Invalid("cannot encode message"))?;
        if s.len() + 1 > MAX_LINE_BYTES {
            return Err(CoreError::Invalid("message too long"));
        }
        s.push('\n');
        Ok(s)
    }

    /// Parse and validate one line (with or without the trailing newline).
    pub fn parse(line: &[u8]) -> Result<Self> {
        if line.len() > MAX_LINE_BYTES {
            return Err(CoreError::Invalid("line too long"));
        }
        let text =
            std::str::from_utf8(line).map_err(|_| CoreError::Invalid("line is not UTF-8"))?;
        let m: Message = serde_json::from_str(text.trim_end_matches(['\r', '\n']))
            .map_err(|_| CoreError::Invalid("malformed message"))?;
        m.validate()?;
        Ok(m)
    }

    fn validate(&self) -> Result<()> {
        if let Message::Flow {
            t,
            path,
            remote,
            proto,
            tx,
            rx,
            ..
        } = self
        {
            if *t < 0 {
                return Err(CoreError::Invalid("negative timestamp"));
            }
            if path.is_empty()
                || path.chars().count() > MAX_PATH_CHARS
                || path.chars().any(char::is_control)
            {
                return Err(CoreError::Invalid("bad path"));
            }
            if remote.parse::<IpAddr>().is_err() {
                return Err(CoreError::Invalid("bad remote address"));
            }
            if !matches!(proto, 6 | 17) {
                return Err(CoreError::Invalid("bad protocol"));
            }
            if *tx > MAX_BYTES_PER_MESSAGE || *rx > MAX_BYTES_PER_MESSAGE {
                return Err(CoreError::Invalid("implausible byte count"));
            }
        }
        Ok(())
    }
}

/// Turn a validated flow message into a database sample for the active network.
pub fn into_sample(m: &Message, network_name: &str, network_kind: &str) -> Option<FlowSample> {
    let Message::Flow {
        t,
        path,
        remote,
        proto,
        rport,
        tx,
        rx,
    } = m
    else {
        return None;
    };
    let name = path.rsplit(['\\', '/']).next().unwrap_or(path).to_owned();
    Some(FlowSample {
        app_path: path.clone(),
        app_name: name,
        remote_ip: remote.parse().ok()?,
        proto: *proto,
        remote_port: *rport,
        network_name: network_name.to_owned(),
        network_kind: network_kind.to_owned(),
        tx: *tx,
        rx: *rx,
        ts: *t,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flow() -> Message {
        Message::Flow {
            t: 1_790_000_000,
            path: r"C:\Windows\System32\curl.exe".into(),
            remote: "1.1.1.1".into(),
            proto: 6,
            rport: 443,
            tx: 10,
            rx: 20,
        }
    }

    #[test]
    fn roundtrip() {
        let line = flow().to_line().unwrap();
        assert!(line.ends_with('\n'));
        assert_eq!(Message::parse(line.as_bytes()).unwrap(), flow());
        let beat = Message::Beat {
            parsed: 5,
            dropped: 0,
        };
        assert_eq!(
            Message::parse(beat.to_line().unwrap().as_bytes()).unwrap(),
            beat
        );
    }

    #[test]
    fn rejects_garbage_and_unknown() {
        for bad in [
            &b""[..],
            b"not json",
            b"{}",
            br#"{"k":"nope"}"#,
            br#"{"k":"beat","parsed":1,"dropped":0,"extra":1}"#,
            br#"{"k":"beat","parsed":-1,"dropped":0}"#,
            &[0xff, 0xfe][..],
        ] {
            assert!(
                Message::parse(bad).is_err(),
                "{:?}",
                String::from_utf8_lossy(bad)
            );
        }
    }

    #[test]
    fn rejects_out_of_range_values() {
        let mk = |f: &dyn Fn(&mut Message)| {
            let mut m = flow();
            f(&mut m);
            m.to_line().and_then(|l| Message::parse(l.as_bytes()))
        };
        assert!(mk(&|m| if let Message::Flow { t, .. } = m {
            *t = -1
        })
        .is_err());
        assert!(mk(&|m| if let Message::Flow { path, .. } = m {
            path.clear()
        })
        .is_err());
        assert!(mk(&|m| if let Message::Flow { path, .. } = m {
            *path = "a\nb".into()
        })
        .is_err());
        assert!(mk(&|m| if let Message::Flow { remote, .. } = m {
            *remote = "example.com".into()
        })
        .is_err());
        assert!(mk(&|m| if let Message::Flow { proto, .. } = m {
            *proto = 1
        })
        .is_err());
        assert!(mk(&|m| if let Message::Flow { tx, .. } = m {
            *tx = u64::MAX
        })
        .is_err());
        assert!(mk(&|_| {}).is_ok());
    }

    #[test]
    fn rejects_oversized_lines() {
        let long = format!(
            r#"{{"k":"flow","t":1,"path":"{}","remote":"1.1.1.1","proto":6,"rport":1,"tx":0,"rx":0}}"#,
            "p".repeat(MAX_LINE_BYTES)
        );
        assert!(Message::parse(long.as_bytes()).is_err());
        let m = Message::Flow {
            t: 1,
            path: "p".repeat(MAX_LINE_BYTES),
            remote: "1.1.1.1".into(),
            proto: 6,
            rport: 1,
            tx: 0,
            rx: 0,
        };
        assert!(m.to_line().is_err());
    }

    #[test]
    fn into_sample_maps_fields() {
        let s = into_sample(&flow(), "RK hotspot", "wifi").unwrap();
        assert_eq!(s.app_name, "curl.exe");
        assert_eq!(s.network_name, "RK hotspot");
        assert_eq!((s.tx, s.rx, s.proto, s.remote_port), (10, 20, 6, 443));
        assert!(into_sample(
            &Message::Beat {
                parsed: 1,
                dropped: 0
            },
            "n",
            "k"
        )
        .is_none());
    }

    #[test]
    fn accepts_crlf_line_endings() {
        let mut line = flow().to_line().unwrap();
        line.insert(line.len() - 1, '\r');
        assert!(Message::parse(line.as_bytes()).is_ok());
    }
}
