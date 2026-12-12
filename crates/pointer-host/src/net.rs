//! Pemilihan alamat IP: LAN rumah (192.168/10.x) dan Tailscale (100.64.0.0/10).

use std::net::Ipv4Addr;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Enumerasi adapter jaringan mahal untuk dipanggil tiap poll panel — cache 10 dtk.
static CACHE: OnceLock<Mutex<(Instant, Vec<Ipv4Addr>)>> = OnceLock::new();

pub fn all_ipv4() -> Vec<Ipv4Addr> {
    let cache = CACHE.get_or_init(|| Mutex::new((Instant::now() - Duration::from_secs(11), Vec::new())));
    if let Ok(mut guard) = cache.lock() {
        if guard.0.elapsed() < Duration::from_secs(10) {
            return guard.1.clone();
        }
        let fresh = enumerate_ipv4();
        *guard = (Instant::now(), fresh.clone());
        fresh
    } else {
        enumerate_ipv4()
    }
}

fn enumerate_ipv4() -> Vec<Ipv4Addr> {
    if_addrs::get_if_addrs()
        .map(|list| {
            list.iter()
                .filter_map(|i| match i.ip() {
                    std::net::IpAddr::V4(v4) if !v4.is_loopback() => Some(v4),
                    _ => None,
                })
                .map(|v4| v4.octets().into())
                .collect()
        })
        .unwrap_or_default()
}

pub fn is_private_lan(ip: &Ipv4Addr) -> bool {
    let o = ip.octets();
    (o[0] == 192 && o[1] == 168)
        || (o[0] == 10)
        || (o[0] == 172 && (16..=31).contains(&o[1]))
}

pub fn is_tailscale(ip: &Ipv4Addr) -> bool {
    let o = ip.octets();
    o[0] == 100 && (64..=127).contains(&o[1])
}

pub fn pick_lan(ips: &[Ipv4Addr]) -> Option<Ipv4Addr> {
    // Utamakan 192.168 (paling umum di rumah/kantor), lalu 10.x, lalu 172.16.x.
    let rank = |ip: &Ipv4Addr| {
        let o = ip.octets();
        if o[0] == 192 && o[1] == 168 {
            0
        } else if o[0] == 10 {
            1
        } else if o[0] == 172 {
            2
        } else {
            3
        }
    };
    ips.iter()
        .filter(|ip| is_private_lan(ip))
        .min_by_key(|ip| rank(ip))
        .copied()
}

pub fn pick_tailscale(ips: &[Ipv4Addr]) -> Option<Ipv4Addr> {
    ips.iter().find(|ip| is_tailscale(ip)).copied()
}

pub fn lan_ip() -> Option<Ipv4Addr> {
    pick_lan(&all_ipv4())
}

pub fn tailscale_ip() -> Option<Ipv4Addr> {
    pick_tailscale(&all_ipv4())
}

pub fn host_name() -> String {
    std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "PointerPPT".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(s: &str) -> Ipv4Addr {
        s.parse().unwrap()
    }

    #[test]
    fn picks_expected_addresses() {
        let ips = vec![v("100.64.0.2"), v("10.0.0.5"), v("192.168.1.9"), v("8.8.8.8")];
        assert_eq!(pick_lan(&ips), Some(v("192.168.1.9")));
        assert_eq!(pick_tailscale(&ips), Some(v("100.64.0.2")));
        assert_eq!(pick_tailscale(&[v("192.168.1.9")]), None);
        assert!(!is_tailscale(&v("100.128.0.1")));
        assert!(is_tailscale(&v("100.127.255.1")));
        assert!(is_private_lan(&v("172.20.1.1")));
        assert!(!is_private_lan(&v("172.32.1.1")));
    }
}
