//! Where this machine can be reached, best first.
//!
//! What a pairing link, an invitation and the sharing pane's address picker
//! all need: the addresses another device could dial. Listed from the
//! operating system's interfaces rather than guessed from the routing table,
//! which is what this used to do -- ask which source address a packet to a
//! probe address would leave from. That misses the one address worth most.
//! Tailscale routes each peer on its own, not the whole of `100.64.0.0/10`,
//! so a probe to `100.64.0.1` left by the default route and came back as the
//! home network's address: a link that worked on the wifi at home and nowhere
//! else, and a picker that never offered the tailnet at all.
//!
//! # The order
//!
//! A tailnet address first: it is reachable from outside the building, it is
//! already encrypted, and it does not change when somebody joins a different
//! wifi. Then a private IPv4 address (the home network), then any other IPv4
//! address, then IPv6. Bridges a container runtime or a virtual machine
//! manager made -- `docker0`, `br-…`, `virbr0` -- are left out: nothing on
//! another device can reach them, and a machine with Docker on it has several.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

/// One address of one interface, as the operating system lists them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub interface: String,
    pub ip: IpAddr,
}

/// The addresses another device could reach this machine at, best first.
pub fn advertisable() -> Vec<IpAddr> {
    rank(listed(false))
}

/// [`advertisable`], for a listener on `listen`: only the addresses it
/// actually answers on. A listener on `0.0.0.0` answers on every IPv4 address
/// and on no IPv6 one, so offering an IPv6 address for it would be a link
/// nothing answers.
pub fn advertisable_for(listen: SocketAddr) -> Vec<IpAddr> {
    let ip = listen.ip();
    if !ip.is_unspecified() {
        return vec![ip];
    }
    advertisable().into_iter().filter(|a| a.is_ipv4() == ip.is_ipv4()).collect()
}

/// The `host:port` to put in a link for a listener on `listen`.
///
/// The listening address when it names one, and otherwise the best address
/// this machine has -- `0.0.0.0:7397` is the right thing to listen on and the
/// wrong thing to tell anybody to dial. Loopback when there is nothing else,
/// which is at least true.
pub fn link_host(listen: SocketAddr) -> String {
    match advertisable_for(listen).first() {
        Some(ip) => SocketAddr::new(*ip, listen.port()).to_string(),
        None => SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), listen.port()).to_string(),
    }
}

/// `raw` as `host:port`: left alone when it already says a port, otherwise
/// given `port`. A bare IPv6 address is bracketed first.
pub fn with_port(raw: &str, port: u16) -> String {
    let raw = raw.trim();
    if raw.parse::<SocketAddr>().is_ok() {
        return raw.to_string();
    }
    if let Ok(ip) = raw.parse::<IpAddr>() {
        return SocketAddr::new(ip, port).to_string();
    }
    // A name: it names a port only if it has a colon (and a name has no
    // other reason to).
    if raw.contains(':') { raw.to_string() } else { format!("{raw}:{port}") }
}

/// Is `ip` an address on the tailnet: Tailscale's share of the carrier-grade
/// NAT range, or its IPv6 prefix?
pub fn is_tailnet(ip: &IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, ..] = v4.octets();
            a == 100 && (64..128).contains(&b)
        }
        IpAddr::V6(v6) => v6.segments()[..3] == [0xfd7a, 0x115c, 0xa1e0],
    }
}

/// Does any interface on this machine have `ip`, bridges and loopback
/// included? When the interfaces cannot be read at all the answer is yes:
/// this is asked to decide whether to override what somebody chose, and not
/// knowing is no reason to.
pub fn machine_has(ip: &IpAddr) -> bool {
    match if_addrs::get_if_addrs() {
        Ok(interfaces) => interfaces.iter().any(|i| i.ip() == *ip),
        Err(_) => true,
    }
}

/// Where to actually listen when asked to listen on `listen`.
///
/// `listen` itself, unless it names a network address this machine no
/// longer has -- the home network's address on somebody else's wifi, one
/// DHCP has since handed out differently. Then every address of the same
/// family, rather than failing to bind and leaving sharing off until
/// somebody goes looking for why. That is what an address chosen before the
/// pane defaulted to every network usually is: the first one in the list,
/// which nobody meant as a restriction.
///
/// Never for a tailnet address. Choosing one is choosing *only* the tailnet,
/// and a laptop whose tailnet is down on a café's wifi must not answer on
/// that wifi instead; it fails to bind and says so, as it always did.
pub fn bindable(listen: SocketAddr) -> SocketAddr {
    let ip = listen.ip();
    if ip.is_unspecified() || ip.is_loopback() || is_tailnet(&ip) || machine_has(&ip) {
        return listen;
    }
    let every = match ip {
        IpAddr::V4(_) => IpAddr::V4(Ipv4Addr::UNSPECIFIED),
        IpAddr::V6(_) => IpAddr::V6(Ipv6Addr::UNSPECIFIED),
    };
    SocketAddr::new(every, listen.port())
}

/// Every address of every interface that is up (or, as a tunnel such as the
/// tailnet's reports itself, of unknown state). With `all`, down ones too.
fn listed(all: bool) -> Vec<Found> {
    use if_addrs::IfOperStatus;
    let Ok(interfaces) = if_addrs::get_if_addrs() else { return Vec::new() };
    interfaces
        .into_iter()
        .filter(|i| all || matches!(i.oper_status, IfOperStatus::Up | IfOperStatus::Unknown))
        .map(|i| Found { ip: i.ip(), interface: i.name })
        .collect()
}

/// The addresses in `found` worth offering, best first, each once.
pub fn rank(found: Vec<Found>) -> Vec<IpAddr> {
    let mut usable: Vec<IpAddr> = found
        .into_iter()
        .filter(|f| !is_virtual_bridge(&f.interface))
        .map(|f| f.ip)
        .filter(|ip| !ip.is_loopback() && !ip.is_unspecified() && !is_link_local(ip))
        .collect();
    // Stable, so two addresses of the same kind keep the order the operating
    // system listed them in.
    usable.sort_by_key(kind);
    let mut seen = Vec::with_capacity(usable.len());
    usable.retain(|ip| {
        let fresh = !seen.contains(ip);
        seen.push(*ip);
        fresh
    });
    usable
}

fn kind(ip: &IpAddr) -> u8 {
    match ip {
        IpAddr::V4(_) if is_tailnet(ip) => 0,
        IpAddr::V4(v4) if v4.is_private() => 1,
        IpAddr::V4(_) => 2,
        IpAddr::V6(_) if is_tailnet(ip) => 3,
        IpAddr::V6(_) => 4,
    }
}

fn is_link_local(ip: &IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_link_local(),
        IpAddr::V6(v6) => (v6.segments()[0] & 0xffc0) == 0xfe80,
    }
}

/// An interface a container runtime or a virtual machine manager made for
/// its guests, which nothing on another device can reach.
fn is_virtual_bridge(name: &str) -> bool {
    const PREFIXES: &[&str] = &[
        "docker", "br-", "virbr", "veth", "cni", "flannel", "cali", "podman", "lxcbr", "lxdbr",
        "vmnet", "vboxnet", "kube",
    ];
    PREFIXES.iter().any(|p| name.starts_with(p))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(interface: &str, ip: &str) -> Found {
        Found { interface: interface.into(), ip: ip.parse().unwrap() }
    }

    #[test]
    fn the_tailnet_comes_first_and_bridges_are_left_out() {
        // This machine's interfaces on the day the pairing link said
        // `10.0.0.30` and no phone off the home wifi could use it.
        let ranked = rank(vec![
            at("lo", "127.0.0.1"),
            at("enp2s0", "10.0.0.30"),
            at("docker0", "172.17.0.1"),
            at("br-341ac2bbcf7c", "172.19.0.1"),
            at("virbr0", "192.168.122.1"),
            at("tailscale0", "100.70.65.114"),
            at("tailscale0", "fd7a:115c:a1e0::a901:4197"),
            at("enp2s0", "fe80::1"),
        ]);
        let ranked: Vec<String> = ranked.iter().map(ToString::to_string).collect();
        assert_eq!(ranked, ["100.70.65.114", "10.0.0.30", "fd7a:115c:a1e0::a901:4197"]);
    }

    #[test]
    fn a_public_address_comes_after_a_private_one_and_ipv6_last() {
        let ranked = rank(vec![
            at("eth1", "2001:db8::5"),
            at("eth0", "203.0.113.7"),
            at("wlan0", "192.168.1.20"),
            at("wlan0", "192.168.1.20"),
            at("eth9", "169.254.3.4"),
        ]);
        let ranked: Vec<String> = ranked.iter().map(ToString::to_string).collect();
        assert_eq!(ranked, ["192.168.1.20", "203.0.113.7", "2001:db8::5"]);
    }

    #[test]
    fn a_host_gets_the_port_only_when_it_names_none() {
        assert_eq!(with_port("100.70.65.114", 7397), "100.70.65.114:7397");
        assert_eq!(with_port("box.tail1234.ts.net", 7397), "box.tail1234.ts.net:7397");
        assert_eq!(with_port("box.tail1234.ts.net:8443", 7397), "box.tail1234.ts.net:8443");
        assert_eq!(with_port("fd7a:115c:a1e0::1", 7397), "[fd7a:115c:a1e0::1]:7397");
        assert_eq!(with_port(" 10.0.0.30:9000 ", 7397), "10.0.0.30:9000");
    }

    #[test]
    fn only_carrier_grade_nat_and_tailscale_v6_count_as_the_tailnet() {
        for yes in ["100.64.0.1", "100.70.65.114", "100.127.255.254", "fd7a:115c:a1e0::1"] {
            assert!(is_tailnet(&yes.parse().unwrap()), "{yes}");
        }
        for no in ["100.63.255.255", "100.128.0.1", "10.0.0.1", "fd00::1"] {
            assert!(!is_tailnet(&no.parse().unwrap()), "{no}");
        }
    }

    #[test]
    fn a_listener_on_every_ipv4_address_is_offered_only_ipv4_ones() {
        let listen: SocketAddr = "0.0.0.0:7397".parse().unwrap();
        assert!(advertisable_for(listen).iter().all(IpAddr::is_ipv4));
        let named: SocketAddr = "10.1.2.3:7397".parse().unwrap();
        assert_eq!(advertisable_for(named), vec!["10.1.2.3".parse::<IpAddr>().unwrap()]);
        assert_eq!(link_host(named), "10.1.2.3:7397");
    }

    #[test]
    fn an_address_this_machine_does_not_have_falls_back_to_every_one() {
        // TEST-NET-3: no machine running this test has it.
        let gone: SocketAddr = "203.0.113.250:7397".parse().unwrap();
        assert_eq!(bindable(gone), "0.0.0.0:7397".parse().unwrap());
        let gone6: SocketAddr = "[2001:db8::fe]:7397".parse().unwrap();
        assert_eq!(bindable(gone6), "[::]:7397".parse().unwrap());
        // Choosing the tailnet is choosing nothing else: not widened when it
        // is down. 100.127.255.253 is in the range and on nobody's machine.
        for kept in ["0.0.0.0:7397", "127.0.0.1:7397", "[::]:7397", "100.127.255.253:7397"] {
            let kept: SocketAddr = kept.parse().unwrap();
            assert_eq!(bindable(kept), kept);
        }
    }
}
