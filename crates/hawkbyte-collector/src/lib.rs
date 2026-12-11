//! Per-second aggregation of raw ETW events into flow messages.
#![forbid(unsafe_code)]

use std::collections::HashMap;
use std::net::IpAddr;

use hawkbyte_core::model::Scope;
use hawkbyte_core::wire::Message;
use hawkbyte_win::payload::{Direction, NetEvent, Proto};

/// Most distinct flows tracked per second; extra flows are counted as dropped.
pub const MAX_FLOWS: usize = 50_000;
/// Path cache is cleared this often so a reused process id cannot keep a stale name for long.
pub const PATH_CACHE_SECS: i64 = 60;
const UNRESOLVED: &str = "(unresolved)";

type Key = (u32, IpAddr, u8, u16);

pub struct Aggregator<F: FnMut(u32) -> Option<String>> {
    resolve: F,
    paths: HashMap<u32, String>,
    paths_cleared_at: i64,
    flows: HashMap<Key, (u64, u64)>,
    pub dropped_flows: u64,
}

impl<F: FnMut(u32) -> Option<String>> Aggregator<F> {
    pub fn new(resolve: F, now: i64) -> Self {
        Self {
            resolve,
            paths: HashMap::new(),
            paths_cleared_at: now,
            flows: HashMap::new(),
            dropped_flows: 0,
        }
    }

    /// Add one event. Loopback traffic is ignored here to save work.
    pub fn add(&mut self, ev: &NetEvent) {
        if Scope::of(&ev.remote) == Scope::Loopback {
            return;
        }
        let proto = match ev.proto {
            Proto::Tcp => 6,
            Proto::Udp => 17,
        };
        let key = (ev.pid, ev.remote, proto, ev.remote_port);
        if !self.flows.contains_key(&key) && self.flows.len() >= MAX_FLOWS {
            self.dropped_flows += 1;
            return;
        }
        let e = self.flows.entry(key).or_default();
        let bytes = u64::from(ev.bytes);
        match ev.dir {
            Direction::Send => e.0 = e.0.saturating_add(bytes),
            Direction::Recv => e.1 = e.1.saturating_add(bytes),
        }
    }

    /// Emit and clear the current second's flows.
    pub fn drain(&mut self, now: i64) -> Vec<Message> {
        if now - self.paths_cleared_at >= PATH_CACHE_SECS {
            self.paths.clear();
            self.paths_cleared_at = now;
        }
        let flows = std::mem::take(&mut self.flows);
        let mut out = Vec::with_capacity(flows.len());
        for ((pid, ip, proto, rport), (tx, rx)) in flows {
            let resolve = &mut self.resolve;
            let path = self
                .paths
                .entry(pid)
                .or_insert_with(|| resolve(pid).unwrap_or_else(|| UNRESOLVED.to_owned()))
                .clone();
            out.push(Message::Flow {
                t: now,
                path,
                remote: ip.to_string(),
                proto,
                rport,
                tx,
                rx,
            });
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(pid: u32, ip: &str, port: u16, dir: Direction, bytes: u32, proto: Proto) -> NetEvent {
        NetEvent {
            pid,
            bytes,
            dir,
            proto,
            remote: ip.parse().unwrap(),
            remote_port: port,
            local_port: 50_000,
        }
    }

    fn agg() -> Aggregator<impl FnMut(u32) -> Option<String>> {
        Aggregator::new(
            |pid| (pid != 4).then(|| format!(r"C:\apps\p{pid}.exe")),
            1000,
        )
    }

    fn flow_of(m: &Message) -> (&str, &str, u8, u16, u64, u64) {
        match m {
            Message::Flow {
                path,
                remote,
                proto,
                rport,
                tx,
                rx,
                ..
            } => (path, remote, *proto, *rport, *tx, *rx),
            Message::Beat { .. } => ("", "", 0, 0, 0, 0),
        }
    }

    #[test]
    fn sums_per_flow_and_direction() {
        let mut a = agg();
        a.add(&ev(7, "1.1.1.1", 443, Direction::Send, 100, Proto::Tcp));
        a.add(&ev(7, "1.1.1.1", 443, Direction::Send, 50, Proto::Tcp));
        a.add(&ev(7, "1.1.1.1", 443, Direction::Recv, 1000, Proto::Tcp));
        let out = a.drain(1001);
        assert_eq!(out.len(), 1);
        assert_eq!(
            flow_of(&out[0]),
            (r"C:\apps\p7.exe", "1.1.1.1", 6, 443, 150, 1000)
        );
    }

    #[test]
    fn separates_pid_remote_proto_and_port() {
        let mut a = agg();
        a.add(&ev(7, "1.1.1.1", 443, Direction::Recv, 1, Proto::Tcp));
        a.add(&ev(8, "1.1.1.1", 443, Direction::Recv, 1, Proto::Tcp));
        a.add(&ev(7, "1.0.0.1", 443, Direction::Recv, 1, Proto::Tcp));
        a.add(&ev(7, "1.1.1.1", 443, Direction::Recv, 1, Proto::Udp));
        a.add(&ev(7, "1.1.1.1", 80, Direction::Recv, 1, Proto::Tcp));
        assert_eq!(a.drain(1001).len(), 5);
    }

    #[test]
    fn drain_clears_state() {
        let mut a = agg();
        a.add(&ev(7, "1.1.1.1", 443, Direction::Recv, 1, Proto::Tcp));
        assert_eq!(a.drain(1001).len(), 1);
        assert!(a.drain(1002).is_empty());
    }

    #[test]
    fn loopback_is_ignored_but_lan_is_kept() {
        let mut a = agg();
        a.add(&ev(7, "127.0.0.1", 3000, Direction::Send, 99, Proto::Tcp));
        a.add(&ev(7, "::1", 3000, Direction::Send, 99, Proto::Tcp));
        a.add(&ev(7, "192.168.1.5", 445, Direction::Send, 5, Proto::Tcp));
        let out = a.drain(1001);
        assert_eq!(out.len(), 1);
        assert_eq!(flow_of(&out[0]).1, "192.168.1.5");
    }

    #[test]
    fn unresolvable_process_gets_a_stable_placeholder() {
        let mut a = agg();
        a.add(&ev(4, "1.1.1.1", 443, Direction::Recv, 9, Proto::Tcp));
        let out = a.drain(1001);
        assert_eq!(flow_of(&out[0]).0, "(unresolved)");
        // the placeholder must itself pass wire validation
        assert!(Message::parse(out[0].to_line().unwrap().as_bytes()).is_ok());
    }

    #[test]
    fn every_message_passes_wire_validation() {
        let mut a = agg();
        a.add(&ev(
            7,
            "2606:4700::1111",
            443,
            Direction::Recv,
            1,
            Proto::Udp,
        ));
        a.add(&ev(9, "8.8.8.8", 53, Direction::Send, 70, Proto::Udp));
        for m in a.drain(1001) {
            assert!(Message::parse(m.to_line().unwrap().as_bytes()).is_ok());
        }
    }

    #[test]
    fn flow_table_is_bounded() {
        let mut a = agg();
        for port in 0..=u16::MAX {
            a.add(&ev(7, "1.1.1.1", port, Direction::Recv, 1, Proto::Tcp));
        }
        for i in 0..40_000u32 {
            let ip = format!("9.{}.{}.{}", (i >> 16) & 255, (i >> 8) & 255, i & 255);
            a.add(&ev(7, &ip, 443, Direction::Recv, 1, Proto::Tcp));
        }
        assert!(a.drain(1001).len() <= MAX_FLOWS);
        assert!(a.dropped_flows > 0);
    }

    #[test]
    fn byte_counters_saturate_instead_of_overflowing() {
        let mut a = agg();
        for _ in 0..3 {
            a.add(&ev(
                7,
                "1.1.1.1",
                443,
                Direction::Recv,
                u32::MAX,
                Proto::Tcp,
            ));
        }
        let out = a.drain(1001);
        assert_eq!(flow_of(&out[0]).5, 3 * u64::from(u32::MAX));
    }

    #[test]
    fn path_cache_is_refreshed_after_the_interval() {
        let mut calls = 0u32;
        let mut a = Aggregator::new(
            |_| {
                calls += 1;
                Some(format!(r"C:\apps\v{calls}.exe"))
            },
            1000,
        );
        a.add(&ev(7, "1.1.1.1", 443, Direction::Recv, 1, Proto::Tcp));
        let first = a.drain(1001);
        a.add(&ev(7, "1.1.1.1", 443, Direction::Recv, 1, Proto::Tcp));
        let cached = a.drain(1002);
        assert_eq!(
            flow_of(&first[0]).0,
            flow_of(&cached[0]).0,
            "cached within the interval"
        );
        a.add(&ev(7, "1.1.1.1", 443, Direction::Recv, 1, Proto::Tcp));
        let refreshed = a.drain(1001 + PATH_CACHE_SECS);
        assert_ne!(
            flow_of(&first[0]).0,
            flow_of(&refreshed[0]).0,
            "re-resolved after the interval"
        );
    }
}
