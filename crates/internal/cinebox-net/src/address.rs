//! Which addresses belong to the internet and which to the user's own machine and network.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

const LOCAL_SUFFIXES: [&str; 5] = [".localhost", ".local", ".lan", ".internal", ".home.arpa"];

fn is_internet_v4(ip: Ipv4Addr) -> bool {
    !matches!(
        ip.octets(),
        [0 | 10 | 127 | 224..=255, _, _, _]
            | [100, 64..=127, _, _]
            | [169, 254, _, _]
            | [172, 16..=31, _, _]
            | [192, 0, 0 | 2, _]
            | [192, 88, 99, _]
            | [192, 168, _, _]
            | [198, 18 | 19, _, _]
            | [198, 51, 100, _]
            | [203, 0, 113, _]
    )
}

fn embedded_v4(ip: Ipv6Addr) -> Option<Ipv4Addr> {
    if let Some(mapped) = ip.to_ipv4_mapped() {
        return Some(mapped);
    }

    // NAT64 (`64:ff9b::/96`) and 6to4 (`2002::/16`) addresses lead to the IPv4 one inside them.
    let ([0x64, 0xff9b, 0, 0, 0, 0, high, low] | [0x2002, high, low, ..]) = ip.segments() else { return None };

    let [first, second] = high.to_be_bytes();
    let [third, fourth] = low.to_be_bytes();

    Some(Ipv4Addr::new(first, second, third, fourth))
}

fn is_internet_v6(ip: Ipv6Addr) -> bool {
    if let Some(embedded) = embedded_v4(ip) {
        return is_internet_v4(embedded);
    }

    // Global unicast is 2000::/3; inside it, 2001::/23 holds Teredo and other special uses, the rest is documentation.
    match ip.segments() {
        [0x2001, 0x0000..=0x01ff | 0x0db8, ..] | [0x3fff, 0x0000..=0x0fff, ..] => false,
        [first, ..] => (0x2000..=0x3fff).contains(&first),
    }
}

fn is_internet(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => is_internet_v4(ip),
        IpAddr::V6(ip) => is_internet_v6(ip),
    }
}

/// Whether a DNS answer may be connected to. A VPN with fake IPs answers every name from 198.18.0.0/15 and takes the
/// connection over, so that range is fine as an answer and still refused as a literal in a url.
pub(crate) fn is_internet_answer(ip: IpAddr) -> bool {
    let is_fake_ip = matches!(ip, IpAddr::V4(ip) if matches!(ip.octets(), [198, 18 | 19, _, _]));

    is_fake_ip || is_internet(ip)
}

/// Whether the host of a url may be on the internet, as far as its text tells. `host` is what `Url::host_str` gives.
///
/// Everything reserved is refused: private, loopback, link-local, carrier NAT, documentation, multicast. An IPv6
/// address that carries an IPv4 one is judged by the IPv4 address.
#[must_use]
pub fn is_internet_host(host: &str) -> bool {
    let address = host.trim_start_matches('[').trim_end_matches(']');

    if let Ok(ip) = address.parse::<IpAddr>() {
        return is_internet(ip);
    }

    let name = host.trim_end_matches('.').to_ascii_lowercase();

    // Behind a proxy nobody checks what the name resolves to, so names that can only be local are refused here.
    name.contains('.') && !LOCAL_SUFFIXES.iter().any(|suffix| name.ends_with(suffix))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_and_reserved_literals_are_refused() {
        let hosts = [
            "127.0.0.1",
            "0.0.0.0",
            "10.1.2.3",
            "100.64.0.1",
            "169.254.169.254",
            "172.31.255.1",
            "192.168.1.1",
            "198.18.0.5",
            "224.0.0.1",
            "255.255.255.255",
            "[::1]",
            "[::]",
            "[::ffff:192.168.1.1]",
            "[64:ff9b::a00:1]",
            "[2002:c0a8:101::1]",
            "[2001:db8::1]",
            "[fd00::1]",
            "[fe80::1]",
            "[ff02::1]",
        ];

        for host in hosts {
            assert!(!is_internet_host(host), "{host}");
        }
    }

    #[test]
    fn local_names_are_refused() {
        for host in ["localhost", "LOCALHOST.", "app.localhost", "router", "nas.local", "tv.lan", "db.internal"] {
            assert!(!is_internet_host(host), "{host}");
        }
    }

    #[test]
    fn public_hosts_pass() {
        let hosts = ["example.com", "example.com.", "1.1.1.1", "172.32.0.1", "[2606:4700::1111]", "[::ffff:8.8.8.8]"];

        for host in hosts {
            assert!(is_internet_host(host), "{host}");
        }
    }

    #[test]
    fn a_fake_ip_passes_only_as_a_dns_answer() {
        let fake = IpAddr::V4(Ipv4Addr::new(198, 18, 0, 5));

        assert!(is_internet_answer(fake));
        assert!(!is_internet(fake));
        assert!(!is_internet_answer(IpAddr::V4(Ipv4Addr::new(192, 168, 0, 5))));
    }
}
