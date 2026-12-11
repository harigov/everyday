//! No local network to announce on or browse: the phone shells are only ever
//! clients and never announce, and the LAN half of discovery is empty. See
//! the parent module's "Platforms".

use std::net::IpAddr;
use std::time::Duration;

/// An announcement while it is held. There is never one here.
pub enum Announcement {}

pub fn announce(_name: &str, _port: u16, _fingerprint: &str) -> Option<Announcement> {
    None
}

pub fn browse(_wait: Duration) -> Vec<(Vec<IpAddr>, u16)> {
    Vec::new()
}
