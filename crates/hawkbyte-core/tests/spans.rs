//! Waterfall data: flow spans per app, ordered by when each connection first appeared.
#![allow(clippy::unwrap_used, clippy::expect_used)] // test code

use std::net::{IpAddr, Ipv4Addr};

use hawkbyte_core::db::Store;
use hawkbyte_core::model::{FlowSample, Range};

const BASE: i64 = 1_790_000_040; // divisible by 60

fn s(app: &str, ip: [u8; 4], ts: i64, rx: u64) -> FlowSample {
    FlowSample {
        app_path: format!("C:\\apps\\{app}.exe"),
        app_name: app.to_owned(),
        remote_ip: IpAddr::V4(Ipv4Addr::from(ip)),
        proto: 6,
        remote_port: 443,
        network_name: "RK hotspot".into(),
        network_kind: "wifi".into(),
        tx: 1,
        rx,
        ts,
    }
}

fn seeded() -> Store {
    let mut st = Store::open_memory().unwrap();
    st.ingest(
        &[
            // chrome -> 1.1.1.1 active minutes 0,1,2 ; edge -> 2.2.2.2 at minute 5 ; chrome -> 3.3.3.3 at minute 1
            s("chrome", [1, 1, 1, 1], BASE, 100),
            s("chrome", [1, 1, 1, 1], BASE + 60, 100),
            s("chrome", [1, 1, 1, 1], BASE + 130, 100),
            s("chrome", [3, 3, 3, 3], BASE + 70, 50),
            s("edge", [2, 2, 2, 2], BASE + 300, 10),
        ],
        0,
    )
    .unwrap();
    st
}

fn range() -> Range {
    Range::new(BASE - 60, BASE + 3600).unwrap()
}

#[test]
fn spans_cover_first_to_last_minute_ordered_by_start() {
    let st = seeded();
    let spans = st.flow_spans(range(), None, 100).unwrap();
    assert_eq!(spans.len(), 3);
    assert_eq!(spans[0].remote_ip, "1.1.1.1");
    assert_eq!(
        (spans[0].start_ts, spans[0].end_ts),
        (BASE, BASE + 180),
        "minutes 0..=2 end at minute 3"
    );
    assert_eq!(spans[0].rx, 300);
    assert_eq!(spans[1].remote_ip, "3.3.3.3");
    assert_eq!(spans[2].app_name, "edge");
    assert!(spans.windows(2).all(|w| w[0].start_ts <= w[1].start_ts));
}

#[test]
fn spans_can_be_limited_to_one_app() {
    let st = seeded();
    let chrome = st
        .usage_by_app(range(), 10)
        .unwrap()
        .into_iter()
        .find(|a| a.name == "chrome")
        .unwrap();
    let spans = st.flow_spans(range(), Some(chrome.app_id), 100).unwrap();
    assert_eq!(spans.len(), 2);
    assert!(spans.iter().all(|s| s.app_name == "chrome"));
}

#[test]
fn spans_are_clipped_to_the_range() {
    let st = seeded();
    let r = Range::new(BASE + 60, BASE + 200).unwrap();
    let spans = st.flow_spans(r, None, 100).unwrap();
    let first = spans.iter().find(|s| s.remote_ip == "1.1.1.1").unwrap();
    assert_eq!(first.start_ts, BASE + 60, "minute 0 is outside the range");
    assert_eq!(first.rx, 200);
    assert!(spans.iter().all(|s| s.app_name != "edge"));
}

#[test]
fn span_limit_and_validation() {
    let st = seeded();
    assert_eq!(st.flow_spans(range(), None, 1).unwrap().len(), 1);
    assert!(st.flow_spans(range(), Some(0), 10).is_err());
    assert!(st.flow_spans(range(), Some(-1), 10).is_err());
    let empty = Store::open_memory().unwrap();
    assert!(empty.flow_spans(range(), None, 10).unwrap().is_empty());
}
