//! Prints the active network and adapter byte counters (no admin needed).

use hawkbyte_win::net;

fn main() {
    match net::active_network() {
        Some(n) => {
            println!("network: {} ({}, metered: {})", n.name, n.kind, n.metered);
            match net::interface_octets(n.adapter) {
                Ok(Some((tx, rx))) => {
                    println!("adapter totals since up: sent {tx} B, received {rx} B")
                }
                Ok(None) => println!("adapter counters not found"),
                Err(e) => println!("counter error: {e}"),
            }
        }
        None => println!("offline: no internet connection profile"),
    }
}
