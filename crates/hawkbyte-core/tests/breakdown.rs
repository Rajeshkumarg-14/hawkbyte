//! Scenario: one laptop moves between a phone hotspot and home Wi-Fi. The user wants
//! (a) which app used how much, (b) which network used how much, (c) which app used which network.
#![allow(clippy::unwrap_used, clippy::expect_used)] // test code: a failed unwrap is the failure

use std::net::{IpAddr, Ipv4Addr};

use hawkbyte_core::db::Store;
use hawkbyte_core::model::{Bucket, FlowSample, Range};

const T0: i64 = 1_790_000_000;

fn s(app: &str, net: &str, ip: [u8; 4], tx: u64, rx: u64, ts: i64) -> FlowSample {
    FlowSample {
        app_path: format!("C:\\apps\\{app}.exe"),
        app_name: app.to_owned(),
        remote_ip: IpAddr::V4(Ipv4Addr::from(ip)),
        proto: 6,
        remote_port: 443,
        network_name: net.to_owned(),
        network_kind: "wifi".to_owned(),
        tx,
        rx,
        ts,
    }
}

fn seeded() -> Store {
    let mut st = Store::open_memory().unwrap();
    let day2 = T0 + 86_400;
    st.ingest(
        &[
            // hotspot, day 1
            s("chrome", "RK hotspot", [1, 1, 1, 1], 1_000, 9_000, T0),
            s("edge", "RK hotspot", [2, 2, 2, 2], 500, 4_500, T0),
            s("update", "RK hotspot", [3, 3, 3, 3], 0, 20_000, T0),
            // home wifi, day 2
            s("chrome", "Home WiFi", [1, 1, 1, 1], 2_000, 18_000, day2),
            s("steam", "Home WiFi", [4, 4, 4, 4], 100, 90_000, day2),
        ],
        0,
    )
    .unwrap();
    st
}

fn range() -> Range {
    Range::new(T0 - 3600, T0 + 2 * 86_400).unwrap()
}

fn id_of_network(st: &Store, name: &str) -> i64 {
    st.networks()
        .unwrap()
        .into_iter()
        .find(|n| n.name == name)
        .unwrap()
        .network_id
}

#[test]
fn wifi_wise_breakdown() {
    let st = seeded();
    let nets = st.usage_by_network(range()).unwrap();
    assert_eq!(nets.len(), 2);
    // Home: 2_000+18_000+100+90_000 = 110_100 ; Hotspot: 1_000+9_000+500+4_500+20_000 = 35_000
    assert_eq!(nets[0].name, "Home WiFi");
    assert_eq!(nets[0].tx + nets[0].rx, 110_100);
    assert_eq!(nets[0].apps, 2);
    assert_eq!(nets[1].name, "RK hotspot");
    assert_eq!(nets[1].tx + nets[1].rx, 35_000);
    assert_eq!(nets[1].apps, 3);
}

#[test]
fn app_wise_breakdown_all_networks() {
    let st = seeded();
    let apps = st.usage_by_app(range(), 10).unwrap();
    let total: i64 = apps.iter().map(|a| a.tx + a.rx).sum();
    assert_eq!(
        total, 145_100,
        "app view and wifi view must add up to the same total"
    );
    assert_eq!(apps[0].name, "steam");
    let chrome = apps.iter().find(|a| a.name == "chrome").unwrap();
    assert_eq!(chrome.tx + chrome.rx, 30_000, "chrome spans both networks");
}

#[test]
fn app_wise_breakdown_filtered_to_one_wifi() {
    let st = seeded();
    let hot = id_of_network(&st, "RK hotspot");
    let apps = st.usage_by_app_on(range(), Some(hot), 10).unwrap();
    assert_eq!(apps.len(), 3);
    assert_eq!(apps[0].name, "update");
    let chrome = apps.iter().find(|a| a.name == "chrome").unwrap();
    assert_eq!(chrome.tx + chrome.rx, 10_000);
    assert!(
        apps.iter().all(|a| a.name != "steam"),
        "steam never used the hotspot"
    );
}

#[test]
fn which_app_used_which_wifi_matrix() {
    let st = seeded();
    let m = st.app_network_matrix(range(), 100).unwrap();
    assert_eq!(m.len(), 5);
    let cell = |app: &str, net: &str| {
        m.iter()
            .find(|c| c.app_name == app && c.network_name == net)
            .map(|c| c.tx + c.rx)
    };
    assert_eq!(cell("chrome", "RK hotspot"), Some(10_000));
    assert_eq!(cell("chrome", "Home WiFi"), Some(20_000));
    assert_eq!(cell("steam", "Home WiFi"), Some(90_100));
    assert_eq!(cell("steam", "RK hotspot"), None);
    assert_eq!(m.iter().map(|c| c.tx + c.rx).sum::<i64>(), 145_100);
}

#[test]
fn timeline_can_be_filtered_by_network_and_app() {
    let st = seeded();
    let hot = id_of_network(&st, "RK hotspot");
    let days_all = st.timeline_on(range(), Bucket::Day, None, None, 0).unwrap();
    assert_eq!(days_all.len(), 2);
    let days_hot = st
        .timeline_on(range(), Bucket::Day, None, Some(hot), 0)
        .unwrap();
    assert_eq!(days_hot.len(), 1);
    assert_eq!(days_hot[0].tx + days_hot[0].rx, 35_000);
    let chrome = st
        .usage_by_app(range(), 10)
        .unwrap()
        .into_iter()
        .find(|a| a.name == "chrome")
        .unwrap();
    let chrome_hot = st
        .timeline_on(range(), Bucket::Hour, Some(chrome.app_id), Some(hot), 0)
        .unwrap();
    assert_eq!(chrome_hot.iter().map(|p| p.tx + p.rx).sum::<i64>(), 10_000);
}

#[test]
fn unknown_or_invalid_network_filters() {
    let st = seeded();
    assert!(st
        .usage_by_app_on(range(), Some(9_999), 10)
        .unwrap()
        .is_empty());
    assert!(st.usage_by_app_on(range(), Some(0), 10).is_err());
    assert!(st
        .timeline_on(range(), Bucket::Day, None, Some(-4), 0)
        .is_err());
}

#[test]
fn same_ssid_different_kind_is_a_different_network() {
    let mut st = Store::open_memory().unwrap();
    let mut a = s("chrome", "Cafe", [1, 1, 1, 1], 1, 1, T0);
    let mut b = s("chrome", "Cafe", [1, 1, 1, 1], 1, 1, T0);
    a.network_kind = "wifi".into();
    b.network_kind = "ethernet".into();
    st.ingest(&[a, b], 0).unwrap();
    assert_eq!(st.networks().unwrap().len(), 2);
}

#[test]
fn empty_database_returns_empty_breakdowns() {
    let st = Store::open_memory().unwrap();
    assert!(st.usage_by_network(range()).unwrap().is_empty());
    assert!(st.app_network_matrix(range(), 10).unwrap().is_empty());
    assert!(st.networks().unwrap().is_empty());
}
