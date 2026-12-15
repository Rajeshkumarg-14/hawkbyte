//! Which network is the PC on (name, kind, metered) and how many bytes has its adapter moved.
//! Both work without administrator rights.

use std::ffi::c_void;

use windows::Networking::Connectivity::{NetworkCostType, NetworkInformation};
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2, MIB_IF_TABLE2};

use crate::error::WinError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveNetwork {
    /// Profile name: the Wi-Fi SSID, or "Ethernet", and so on.
    pub name: String,
    /// "wifi", "ethernet", "mobile" or "other".
    pub kind: &'static str,
    /// True when Windows treats the connection as metered (limited data plan).
    pub metered: bool,
    /// Adapter GUID as a number, to match against [`interface_octets`].
    pub adapter: u128,
}

/// IANA interface types: 6 Ethernet, 71 IEEE 802.11 Wi-Fi, 243/244 mobile broadband.
fn kind_of(iana: u32) -> &'static str {
    match iana {
        71 => "wifi",
        6 => "ethernet",
        243 | 244 => "mobile",
        _ => "other",
    }
}

/// Clean up a profile name from the OS before it is stored or displayed.
fn clean_name(raw: &str) -> String {
    raw.chars()
        .filter(|c| !c.is_control())
        .take(128)
        .collect::<String>()
        .trim()
        .to_owned()
}

/// The connection Windows uses for internet access, or `None` when offline.
pub fn active_network() -> Option<ActiveNetwork> {
    let profile = NetworkInformation::GetInternetConnectionProfile().ok()?;
    let name = clean_name(&profile.ProfileName().ok()?.to_string_lossy());
    if name.is_empty() {
        return None;
    }
    let adapter = profile.NetworkAdapter().ok()?;
    let kind = kind_of(adapter.IanaInterfaceType().ok()?);
    let guid = adapter.NetworkAdapterId().ok()?;
    let metered = profile
        .GetConnectionCost()
        .and_then(|c| c.NetworkCostType())
        .map(|t| t == NetworkCostType::Fixed || t == NetworkCostType::Variable)
        .unwrap_or(false);
    Some(ActiveNetwork {
        name,
        kind,
        metered,
        adapter: guid.to_u128(),
    })
}

/// Frees the IP Helper table on drop.
struct Table(*mut MIB_IF_TABLE2);

impl Drop for Table {
    fn drop(&mut self) {
        // SAFETY: the pointer came from GetIfTable2 and is freed exactly once.
        unsafe { FreeMibTable(self.0 as *const c_void) };
    }
}

/// Total `(sent, received)` octets of the adapter with this GUID since it came up.
/// Returns `Ok(None)` if no such adapter exists right now.
pub fn interface_octets(adapter: u128) -> Result<Option<(u64, u64)>, WinError> {
    let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
    // SAFETY: `table` is a valid out pointer; on success Windows allocates the table.
    let r = unsafe { GetIfTable2(&mut table) };
    if r != ERROR_SUCCESS || table.is_null() {
        return Err(WinError::api("GetIfTable2", r.0));
    }
    let guard = Table(table);
    // SAFETY: on success `table` points to NumEntries consecutive rows that stay valid until freed.
    let rows = unsafe {
        let t = &*guard.0;
        std::slice::from_raw_parts(t.Table.as_ptr(), t.NumEntries as usize)
    };
    Ok(rows
        .iter()
        .find(|r| r.InterfaceGuid.to_u128() == adapter)
        .map(|r| (r.OutOctets, r.InOctets)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kind_mapping() {
        assert_eq!(kind_of(71), "wifi");
        assert_eq!(kind_of(6), "ethernet");
        assert_eq!(kind_of(243), "mobile");
        assert_eq!(kind_of(244), "mobile");
        assert_eq!(kind_of(24), "other", "loopback and unknown types");
        assert_eq!(kind_of(0), "other");
    }

    #[test]
    fn names_are_sanitised() {
        assert_eq!(clean_name("My Phone Hotspot"), "My Phone Hotspot");
        assert_eq!(clean_name("  Cafe\u{7}\nWiFi  "), "CafeWiFi");
        assert_eq!(clean_name(&"x".repeat(500)).chars().count(), 128);
        assert_eq!(clean_name("\u{1}\u{2}"), "");
    }

    #[test]
    fn unknown_adapter_is_none() {
        assert_eq!(interface_octets(0x1234_5678).unwrap(), None);
    }

    #[test]
    fn live_network_is_consistent_when_online() {
        let Some(n) = active_network() else {
            return; // offline machine: nothing to check
        };
        assert!(!n.name.is_empty());
        assert!(matches!(n.kind, "wifi" | "ethernet" | "mobile" | "other"));
        let a = interface_octets(n.adapter)
            .unwrap()
            .expect("active adapter must have counters");
        let b = interface_octets(n.adapter).unwrap().expect("still there");
        assert!(b.0 >= a.0 && b.1 >= a.1, "counters never go backwards");
    }
}
