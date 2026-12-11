//! Safe, bounds-checked parsing of Microsoft-Windows-Kernel-Network event payloads.
//!
//! Layout (manifest provider, documented under "TcpIp" / "UdpIp" ETW classes):
//! IPv4 events: PID u32, size u32, daddr u32, saddr u32, dport u16, sport u16, ...
//! IPv6 events: PID u32, size u32, daddr [u8;16], saddr [u8;16], dport u16, sport u16, ...
//! Phase 0 verifies this empirically against interface counters.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Direction {
    Send,
    Recv,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Proto {
    Tcp,
    Udp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NetEvent {
    pub pid: u32,
    pub bytes: u32,
    pub dir: Direction,
    pub proto: Proto,
    pub remote: IpAddr,
    pub remote_port: u16,
    pub local_port: u16,
}

struct Kind {
    dir: Direction,
    proto: Proto,
    v6: bool,
}

fn kind(event_id: u16) -> Option<Kind> {
    let (proto, dir, v6) = match event_id {
        10 => (Proto::Tcp, Direction::Send, false),
        11 => (Proto::Tcp, Direction::Recv, false),
        26 => (Proto::Tcp, Direction::Send, true),
        27 => (Proto::Tcp, Direction::Recv, true),
        42 => (Proto::Udp, Direction::Send, false),
        43 => (Proto::Udp, Direction::Recv, false),
        58 => (Proto::Udp, Direction::Send, true),
        59 => (Proto::Udp, Direction::Recv, true),
        _ => return None,
    };
    Some(Kind { dir, proto, v6 })
}

fn u32_at(d: &[u8], off: usize) -> Option<u32> {
    let b: [u8; 4] = d.get(off..off.checked_add(4)?)?.try_into().ok()?;
    Some(u32::from_le_bytes(b))
}

fn u16_at(d: &[u8], off: usize) -> Option<u16> {
    let b: [u8; 2] = d.get(off..off.checked_add(2)?)?.try_into().ok()?;
    Some(u16::from_le_bytes(b))
}

fn ip4_at(d: &[u8], off: usize) -> Option<Ipv4Addr> {
    let b: [u8; 4] = d.get(off..off.checked_add(4)?)?.try_into().ok()?;
    Some(Ipv4Addr::from(b))
}

fn ip6_at(d: &[u8], off: usize) -> Option<Ipv6Addr> {
    let b: [u8; 16] = d.get(off..off.checked_add(16)?)?.try_into().ok()?;
    Some(Ipv6Addr::from(b))
}

/// Parse one event payload. Returns `None` for unknown event ids or truncated data.
pub fn parse(event_id: u16, data: &[u8]) -> Option<NetEvent> {
    let k = kind(event_id)?;
    let pid = u32_at(data, 0)?;
    let bytes = u32_at(data, 4)?;
    let (remote, port_off) = if k.v6 {
        (IpAddr::V6(ip6_at(data, 8)?), 8 + 16 + 16)
    } else {
        (IpAddr::V4(ip4_at(data, 8)?), 8 + 4 + 4)
    };
    // Ports are stored in network byte order inside the payload.
    let remote_port = u16_at(data, port_off)?.swap_bytes();
    let local_port = u16_at(data, port_off + 2)?.swap_bytes();
    Some(NetEvent {
        pid,
        bytes,
        dir: k.dir,
        proto: k.proto,
        remote,
        remote_port,
        local_port,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v4_payload(
        pid: u32,
        size: u32,
        daddr: [u8; 4],
        saddr: [u8; 4],
        dport: u16,
        sport: u16,
    ) -> Vec<u8> {
        let mut v = Vec::new();
        v.extend_from_slice(&pid.to_le_bytes());
        v.extend_from_slice(&size.to_le_bytes());
        v.extend_from_slice(&daddr);
        v.extend_from_slice(&saddr);
        v.extend_from_slice(&dport.to_be_bytes());
        v.extend_from_slice(&sport.to_be_bytes());
        v
    }

    #[test]
    fn parses_tcp_send_v4() {
        let p = v4_payload(4242, 1500, [1, 1, 1, 1], [10, 0, 0, 2], 443, 50000);
        let e = parse(10, &p).expect("parse");
        assert_eq!(e.pid, 4242);
        assert_eq!(e.bytes, 1500);
        assert_eq!(e.dir, Direction::Send);
        assert_eq!(e.proto, Proto::Tcp);
        assert_eq!(e.remote, IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1)));
        assert_eq!(e.remote_port, 443);
        assert_eq!(e.local_port, 50000);
    }

    #[test]
    fn parses_udp_recv_v6() {
        let mut p = Vec::new();
        p.extend_from_slice(&7u32.to_le_bytes());
        p.extend_from_slice(&1200u32.to_le_bytes());
        p.extend_from_slice(&Ipv6Addr::LOCALHOST.octets());
        p.extend_from_slice(&Ipv6Addr::UNSPECIFIED.octets());
        p.extend_from_slice(&443u16.to_be_bytes());
        p.extend_from_slice(&5353u16.to_be_bytes());
        let e = parse(59, &p).expect("parse");
        assert_eq!(e.dir, Direction::Recv);
        assert_eq!(e.proto, Proto::Udp);
        assert_eq!(e.remote_port, 443);
    }

    #[test]
    fn rejects_truncated_and_unknown() {
        assert!(parse(10, &[0u8; 10]).is_none());
        assert!(parse(10, &[]).is_none());
        assert!(parse(999, &[0u8; 64]).is_none());
    }
}
