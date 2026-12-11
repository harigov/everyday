//! Announcing and browsing over mDNS (DNS-SD), where there is a local network
//! to do it on. The phones have none (`none`).

use super::{FALLBACK_NAME, SERVICE_TYPE, machine_hostname};
use std::net::IpAddr;
use std::time::Duration;

/// DNS labels and instance names are at most 63 bytes.
const LABEL_MAX: usize = 63;

/// An announcement while it is held; dropping it withdraws it and stops the
/// daemon's thread.
pub struct Announcement {
    daemon: mdns_sd::ServiceDaemon,
    fullname: String,
}

/// Announce a server called `name` listening on `port`. `None` when the
/// network refuses (no multicast, no interface): discovery is a
/// convenience, and nothing else depends on it.
pub fn announce(name: &str, port: u16, fingerprint: &str) -> Option<Announcement> {
    let started = (|| {
        let daemon = mdns_sd::ServiceDaemon::new()?;
        let display = instance_name(name);
        let properties = txt_properties(&display, fingerprint);
        // No address given, and `enable_addr_auto`: the daemon announces
        // every interface this machine has and follows it as networks
        // come and go, which a laptop does all day.
        let info = mdns_sd::ServiceInfo::new(
            SERVICE_TYPE,
            &display,
            &format!("{}.local.", host_label(&machine_hostname())),
            "",
            port,
            &properties[..],
        )?
        .enable_addr_auto();
        let fullname = info.get_fullname().to_string();
        daemon.register(info)?;
        Ok::<_, mdns_sd::Error>(Announcement { daemon, fullname })
    })();
    match started {
        Ok(announcement) => {
            tracing::info!("announcing this server on the local network");
            Some(announcement)
        }
        Err(e) => {
            tracing::info!("not announcing on the local network: {e}");
            None
        }
    }
}

impl Drop for Announcement {
    fn drop(&mut self) {
        // Goodbye first, so other machines drop the entry now rather than at
        // the end of its time to live; then the daemon's thread. The wait is
        // short and best-effort, and off the async runtime when there is one:
        // this is dropped from async code (stopping sharing, a server's
        // shutdown), where waiting would hold a worker thread still.
        let daemon = self.daemon.clone();
        let fullname = std::mem::take(&mut self.fullname);
        let goodbye = move || {
            if let Ok(done) = daemon.unregister(&fullname) {
                let _ = done.recv_timeout(Duration::from_millis(300));
            }
            let _ = daemon.shutdown();
        };
        match tokio::runtime::Handle::try_current() {
            Ok(runtime) => {
                runtime.spawn_blocking(goodbye);
            }
            Err(_) => goodbye(),
        }
    }
}

/// The instance name a server is announced under: its display name, kept
/// human. DNS-SD allows any UTF-8 up to 63 bytes, so this only drops control
/// characters, trims, and cuts on a character boundary.
fn instance_name(name: &str) -> String {
    let cleaned: String = name.chars().filter(|c| !c.is_control()).collect();
    let mut out = String::new();
    for c in cleaned.trim().chars() {
        if out.len() + c.len_utf8() > LABEL_MAX {
            break;
        }
        out.push(c);
    }
    let out = out.trim().to_string();
    if out.is_empty() { FALLBACK_NAME.to_string() } else { out }
}

/// A machine's name as one DNS label: its first dotted part, lower-case ASCII
/// letters, digits and hyphens.
fn host_label(raw: &str) -> String {
    let first = raw.trim().split('.').next().unwrap_or("");
    let label: String = first
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' })
        .collect();
    let label = label.trim_matches('-');
    let label = &label[..label.len().min(LABEL_MAX)];
    if label.is_empty() { "jatayu".to_string() } else { label.to_string() }
}

/// The TXT records: the display name, the certificate fingerprint, and the
/// protocol version. Values stay under a record's 255-byte limit.
fn txt_properties(name: &str, fingerprint: &str) -> Vec<(String, String)> {
    vec![
        ("name".to_string(), name.to_string()),
        ("fp".to_string(), fingerprint.chars().take(128).collect()),
        ("v".to_string(), jatayu_service::PROTOCOL.to_string()),
    ]
}

/// Listen for announcements for `wait`: each service's addresses and port,
/// once per service.
pub fn browse(wait: Duration) -> Vec<(Vec<IpAddr>, u16)> {
    let Ok(daemon) = mdns_sd::ServiceDaemon::new() else {
        return Vec::new();
    };
    let Ok(events) = daemon.browse(SERVICE_TYPE) else {
        let _ = daemon.shutdown();
        return Vec::new();
    };
    let deadline = std::time::Instant::now() + wait;
    let mut services: Vec<(String, Vec<IpAddr>, u16)> = Vec::new();
    while let Some(left) = deadline.checked_duration_since(std::time::Instant::now()) {
        match events.recv_timeout(left) {
            Ok(mdns_sd::ServiceEvent::ServiceResolved(service)) => {
                let addresses: Vec<IpAddr> =
                    service.get_addresses().iter().map(|a| a.to_ip_addr()).collect();
                let name = service.get_fullname().to_string();
                // Resolved again (a new address came up): the latest wins.
                services.retain(|(n, _, _)| *n != name);
                services.push((name, addresses, service.get_port()));
            }
            Ok(_) => {}
            Err(_) => break,
        }
    }
    let _ = daemon.stop_browse(SERVICE_TYPE);
    let _ = daemon.shutdown();
    services.into_iter().map(|(_, addresses, port)| (addresses, port)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn instance_names_stay_human() {
        assert_eq!(instance_name("  Sam's vault \n"), "Sam's vault");
        assert_eq!(instance_name("Café Jatayu"), "Café Jatayu");
        assert_eq!(instance_name("\u{7}\t"), "Jatayu");
        let long = "é".repeat(100);
        let cut = instance_name(&long);
        assert!(cut.len() <= LABEL_MAX && cut.chars().all(|c| c == 'é'));
    }

    #[test]
    fn host_names_become_one_dns_label() {
        assert_eq!(host_label("My Laptop.local\n"), "my-laptop");
        assert_eq!(host_label("box.tail1.ts.net"), "box");
        assert_eq!(host_label("   "), "jatayu");
        assert_eq!(host_label("--"), "jatayu");
    }

    #[test]
    fn the_records_carry_name_fingerprint_and_version() {
        let txt = txt_properties("Home", "abc123");
        assert!(txt.contains(&("name".to_string(), "Home".to_string())));
        assert!(txt.contains(&("fp".to_string(), "abc123".to_string())));
        assert!(txt.iter().any(|(k, v)| k == "v" && v.parse::<u32>().is_ok()));
    }
}
