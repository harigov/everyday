//! Finding Jatayu servers nearby, and being found.
//!
//! A server announces itself on the local network over DNS-SD
//! (`_jatayu._tcp.local.`) while it accepts other devices or people: a
//! personal server under this machine's name (a vault is often named after
//! its owner, and an announcement reaches everybody on the network unasked),
//! a household server under the server's name -- never who uses it. A
//! client looks for those announcements, and also asks the local tailscaled
//! for the tailnet's online peers and probes each on [`crate::DEFAULT_PORT`]
//! with the unauthenticated `GET /v1/hello`. Discovery only lists: it never
//! connects. A LAN announcement is anybody's claim, so the interface still
//! asks for the pairing link from that computer; so it does for a tailnet
//! peer that is not this person's own (another user's, tagged, or shared
//! in). Only a peer logged in as the same Tailscale user, untagged, is
//! vouched for as the person's own, so it may be paired with by code. See
//! `docs/plans/onboarding.md`.
//!
//! # Platforms
//!
//! The phone shells are only ever clients and never announce; there,
//! [`Announcer::start`] is `None` and the LAN half of [`find`] is empty. The
//! tailnet half needs tailscaled's Unix socket and is silently empty without
//! it.

// The system's way of announcing and listening, picked once: mDNS where there
// is a network to announce on, and nothing on the phones.
#[cfg(not(any(target_os = "android", target_os = "ios")))]
mod mdns;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
use self::mdns as platform;
#[cfg(any(target_os = "android", target_os = "ios"))]
mod none;
#[cfg(any(target_os = "android", target_os = "ios"))]
use self::none as platform;

use serde::Serialize;
use std::collections::HashSet;
use std::net::{IpAddr, SocketAddr};
use std::time::Duration;

/// The DNS-SD service type a server announces itself under.
pub const SERVICE_TYPE: &str = "_jatayu._tcp.local.";

/// How long one probe may take. A machine that is on but not a Jatayu server
/// answers a TLS handshake slowly or not at all, and the list must not wait
/// on it.
const PROBE: Duration = Duration::from_millis(1500);
/// How many machines are probed at once: enough that a tailnet of fifty
/// answers within a few seconds, few enough not to look like a port scan.
const CONCURRENCY: usize = 16;
const FALLBACK_NAME: &str = "Jatayu";

/// How a server was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum FoundVia {
    /// Announced on this network.
    Lan,
    /// One of this person's own machines on the tailnet answered: same
    /// Tailscale user, no ACL tag, not shared in. Tailscale vouches for the
    /// address *and* for whose it is.
    Tailnet,
    /// Another machine on the tailnet answered -- a family member's, a
    /// tagged server, a device shared in from another tailnet. Tailscale
    /// vouches that it is reachable, not that it is the person's, so it is
    /// treated as a LAN announcement is: pair only from the pairing link,
    /// which carries the fingerprint.
    #[serde(rename = "tailnet-other")]
    TailnetOther,
}

impl FoundVia {
    /// Which entry wins when one server is found twice: the more trusted
    /// way of finding it.
    fn trust_rank(self) -> u8 {
        match self {
            FoundVia::Tailnet => 0,
            FoundVia::TailnetOther => 1,
            FoundVia::Lan => 2,
        }
    }
}

/// A server that answered.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FoundServer {
    /// What the server calls itself: a vault's name, or a server's.
    pub name: String,
    /// `host:port`, as a pairing link's `host` spells it.
    pub host: String,
    pub via: FoundVia,
    /// The fingerprint its certificate had when probed -- a claim to be
    /// checked against what the pairing link or code says, not trust.
    pub fingerprint: String,
    /// A multi-user server (sign in or join), rather than one person's vault
    /// (pair with a code).
    pub multi_user: bool,
    /// One person's vault that is locked right now.
    pub locked: bool,
}

/// Keeps a server announced while it is held; dropping it withdraws the
/// announcement and stops the daemon's thread.
pub struct Announcer {
    _announcement: platform::Announcement,
}

impl Announcer {
    /// Announce a server called `name` listening on `port`. `None` when the
    /// network refuses (no multicast, no interface): discovery is a
    /// convenience, and nothing else depends on it.
    pub fn start(name: &str, port: u16, fingerprint: &str) -> Option<Announcer> {
        platform::announce(name, port, fingerprint).map(|a| Announcer { _announcement: a })
    }

    /// [`Announcer::start`] for a server bound to `address`, unless that is a
    /// loopback address: a listener nobody else can reach is not worth
    /// announcing, and a name that leads nowhere is worse than none. A
    /// wildcard address announces on its port; the daemon finds the
    /// interfaces itself.
    pub fn start_for(name: &str, address: SocketAddr, fingerprint: &str) -> Option<Announcer> {
        if address.ip().is_loopback() {
            return None;
        }
        Self::start(name, address.port(), fingerprint)
    }
}

/// What a personal server is announced as: this machine's name, not the
/// vault's. A vault is often named after its owner ("Sam's vault"), and an
/// announcement goes to everybody on the network, unasked; the vault's name is
/// still told to whoever asks the server itself (`/v1/hello`), as it always
/// was once sharing is on.
pub fn machine_name() -> String {
    let host = machine_hostname();
    if host.trim().is_empty() { FALLBACK_NAME.to_string() } else { host }
}

fn machine_hostname() -> String {
    std::fs::read_to_string("/proc/sys/kernel/hostname")
        .or_else(|_| std::fs::read_to_string("/etc/hostname"))
        .ok()
        .or_else(|| std::env::var("HOSTNAME").ok())
        .or_else(|| std::env::var("COMPUTERNAME").ok())
        .unwrap_or_default()
}

/// Every server found within `wait`, on this network and on the tailnet,
/// one entry per host, never this machine's own announcement twice.
pub async fn find(wait: Duration) -> Vec<FoundServer> {
    let (lan, tailnet) = tokio::join!(find_lan(wait), find_tailnet());
    merge(lan.into_iter().chain(tailnet).collect())
}

/// Whether `ip` is one of this machine's own addresses -- the announcement
/// this machine makes of itself, heard back, or its own tailnet address.
///
/// Asked of the system rather than of a list: binding to an address only
/// succeeds when it is on one of this host's interfaces, every interface
/// included -- a Docker bridge, a VPN -- where
/// [`crate::addresses::advertisable`] leaves the bridges out.
fn is_own(ip: IpAddr) -> bool {
    std::net::UdpSocket::bind(SocketAddr::new(ip, 0)).is_ok()
}

/// One entry per server: the same host twice, or the same certificate reached
/// over the LAN and the tailnet, is one server. The most trusted entry wins
/// ([`FoundVia::trust_rank`]): an own tailnet machine's address is vouched
/// for by Tailscale's own keys, which is what lets the interface pair with it
/// by code, where a LAN announcement is anybody's claim. The rest are sorted by name for a stable list.
fn merge(found: Vec<FoundServer>) -> Vec<FoundServer> {
    let mut found = found;
    found.sort_by_key(|s| s.via.trust_rank());
    let mut hosts = HashSet::new();
    let mut prints = HashSet::new();
    let mut out: Vec<FoundServer> = Vec::new();
    for server in found {
        if !hosts.insert(server.host.clone()) {
            continue;
        }
        if !server.fingerprint.is_empty() && !prints.insert(server.fingerprint.to_lowercase()) {
            continue;
        }
        out.push(server);
    }
    out.sort_by_key(|s| s.name.to_lowercase());
    out
}

/// `host:port` for an address, IPv6 in brackets.
fn host_port(ip: IpAddr, port: u16) -> String {
    SocketAddr::new(ip, port).to_string()
}

/// The addresses worth trying for an announced service, in the order to try
/// them: every IPv4 first, then global IPv6. A loopback or link-local address
/// is no use from another machine (an IPv6 one needs a zone besides), and the
/// announcing machine lists every interface it has -- a Docker bridge sorts
/// before the home network -- so rather than guess which is reachable, each
/// is tried in turn until one answers (see [`ask_first`]).
fn candidates(addresses: &[IpAddr]) -> Vec<IpAddr> {
    let usable = |ip: &IpAddr| match ip {
        IpAddr::V4(v4) => !v4.is_loopback() && !v4.is_link_local() && !v4.is_unspecified(),
        IpAddr::V6(v6) => {
            !v6.is_loopback() && !v6.is_unspecified() && (v6.segments()[0] & 0xffc0) != 0xfe80
        }
    };
    let mut out: Vec<IpAddr> = addresses.iter().copied().filter(usable).collect();
    out.sort_by_key(|ip| (!ip.is_ipv4(), *ip));
    out.dedup();
    out
}

/// Ask `host` whether it is a Jatayu server, and what it calls itself.
async fn ask(host: String, via: FoundVia) -> Option<FoundServer> {
    let (hello, fingerprint) = crate::client::probe(&host, PROBE).await.ok()?;
    Some(FoundServer {
        name: hello.name,
        host,
        via,
        fingerprint,
        multi_user: hello.multi_user,
        locked: hello.locked,
    })
}

/// The first of one server's addresses that answers as a Jatayu server.
async fn ask_first(hosts: Vec<String>, via: FoundVia) -> Option<FoundServer> {
    for host in hosts {
        if let Some(found) = ask(host, via).await {
            return Some(found);
        }
    }
    None
}

/// Probe each server -- a list of its addresses -- a few servers at a time,
/// keeping those that answer.
async fn ask_all(servers: Vec<Vec<String>>, via: FoundVia) -> Vec<FoundServer> {
    use futures::StreamExt;
    futures::stream::iter(servers.into_iter().map(|hosts| ask_first(hosts, via)))
        .buffer_unordered(CONCURRENCY)
        .filter_map(|s| async move { s })
        .collect()
        .await
}

async fn find_lan(wait: Duration) -> Vec<FoundServer> {
    let services =
        tokio::task::spawn_blocking(move || platform::browse(wait)).await.unwrap_or_default();
    // A service all of whose addresses are this machine's is this machine's
    // own announcement, heard back. Any one in common is not enough: two
    // machines running Docker both have 172.17.0.1, and neither is the
    // other. Nor is an address of this machine's worth trying for another's
    // service -- it would reach this machine.
    let servers: Vec<Vec<String>> = services
        .into_iter()
        .filter(|(addresses, _)| !addresses.iter().all(|ip| is_own(*ip)))
        .map(|(addresses, port)| {
            candidates(&addresses)
                .into_iter()
                .filter(|ip| !is_own(*ip))
                .map(|ip| host_port(ip, port))
                .collect()
        })
        .filter(|hosts: &Vec<String>| !hosts.is_empty())
        .collect();
    ask_all(servers, FoundVia::Lan).await
}

/// Probe the tailnet's online peers on Jatayu's port. Empty without
/// tailscaled, or when it is not running. A peer is marked as this person's
/// own only when Tailscale says so (see [`crate::web::tailscale::Peer::owned_by`]);
/// when this machine's own identity cannot be read, none is.
async fn find_tailnet() -> Vec<FoundServer> {
    let Ok(api) = crate::web::tailscale::LocalApi::connect() else {
        return Vec::new();
    };
    let Ok(peers) = api.peers().await else {
        return Vec::new();
    };
    let me = api.status().await.ok().and_then(|s| s.me);
    let mut found = Vec::new();
    for owned in [true, false] {
        let hosts: Vec<Vec<String>> = peers
            .iter()
            .filter(|p| me.as_ref().is_some_and(|me| p.owned_by(me)) == owned)
            .filter_map(|p| p.tailscale_ips.iter().find(|ip| ip.is_ipv4()))
            .filter(|ip| !is_own(**ip))
            .map(|ip| vec![host_port(*ip, crate::DEFAULT_PORT)])
            .collect();
        let via = if owned { FoundVia::Tailnet } else { FoundVia::TailnetOther };
        found.extend(ask_all(hosts, via).await);
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server(name: &str, host: &str, via: FoundVia, fp: &str) -> FoundServer {
        FoundServer {
            name: name.into(),
            host: host.into(),
            via,
            fingerprint: fp.into(),
            multi_user: false,
            locked: false,
        }
    }

    #[test]
    fn an_announced_service_is_reached_by_ipv4_first() {
        let v4: IpAddr = "192.168.1.20".parse().unwrap();
        let v6: IpAddr = "2001:db8::7".parse().unwrap();
        let link_local: IpAddr = "fe80::1".parse().unwrap();
        let docker: IpAddr = "172.17.0.1".parse().unwrap();
        let v4_link_local: IpAddr = "169.254.3.4".parse().unwrap();
        let loopback: IpAddr = "127.0.0.1".parse().unwrap();
        assert_eq!(candidates(&[v6, v4]), vec![v4, v6]);
        assert_eq!(candidates(&[link_local, v6]), vec![v6]);
        assert!(candidates(&[link_local, v4_link_local, loopback]).is_empty());
        // Every IPv4 is tried, not just the lowest: a Docker bridge sorts first.
        assert_eq!(candidates(&[v4, docker, v4]), vec![docker, v4]);
        // Loopback is this machine's; an address from the documentation range is not.
        assert!(is_own(loopback));
        assert!(!is_own("192.0.2.77".parse().unwrap()));
        assert_eq!(host_port(v6, 7397), "[2001:db8::7]:7397");
        assert_eq!(host_port(v4, 7397), "192.168.1.20:7397");
    }

    #[test]
    fn one_server_found_twice_is_listed_once() {
        let merged = merge(vec![
            server("Nas", "192.168.1.5:7397", FoundVia::Lan, "aa"),
            server("Nas", "100.64.0.5:7397", FoundVia::Tailnet, "AA"),
            server("Attic", "192.168.1.9:7397", FoundVia::Lan, "cc"),
            server("Attic", "192.168.1.9:7397", FoundVia::Lan, "cc"),
        ]);
        let hosts: Vec<&str> = merged.iter().map(|s| s.host.as_str()).collect();
        assert_eq!(hosts, ["192.168.1.9:7397", "100.64.0.5:7397"]);
        // Seen on both, the tailnet's entry is the one kept: its address is
        // vouched for, so the interface may pair with it by code.
        assert_eq!(merged[1].via, FoundVia::Tailnet);
    }

    #[test]
    fn another_persons_tailnet_machine_never_outranks_the_owned_one() {
        let merged = merge(vec![
            server("Nas", "192.168.1.5:7397", FoundVia::Lan, "aa"),
            server("Nas", "100.64.0.5:7397", FoundVia::TailnetOther, "aa"),
            server("Mine", "100.64.0.6:7397", FoundVia::Tailnet, "bb"),
            server("Mine", "100.64.0.7:7397", FoundVia::TailnetOther, "bb"),
        ]);
        let via: Vec<FoundVia> = merged.iter().map(|s| s.via).collect();
        assert_eq!(via, [FoundVia::Tailnet, FoundVia::TailnetOther]);
        assert_eq!(serde_json::to_string(&FoundVia::TailnetOther).unwrap(), "\"tailnet-other\"");
    }

    #[test]
    fn a_loopback_listener_is_never_announced() {
        let local: SocketAddr = "127.0.0.1:7397".parse().unwrap();
        assert!(Announcer::start_for("Home", local, "ab").is_none());
    }
}
