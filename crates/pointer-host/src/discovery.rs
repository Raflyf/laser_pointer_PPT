//! mDNS: host mengiklankan diri di LAN; aplikasi HP menemukannya tanpa QR.
//! Token TIDAK pernah masuk TXT record — jalur ini selalu lewat PIN pairing.

use mdns_sd::{ServiceDaemon, ServiceEvent, ServiceInfo};
use pointer_core::MDNS_SERVICE;
use std::collections::HashMap;
use std::time::Duration;

static DAEMON: std::sync::OnceLock<ServiceDaemon> = std::sync::OnceLock::new();

pub fn advertise(hostname: &str, port: u16) -> std::io::Result<()> {
    let daemon = DAEMON.get_or_init(|| ServiceDaemon::new().expect("mDNS daemon"));
    let name = format!("PointerPPT-{hostname}");
    let sanitized: String = name.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
    let mut props: HashMap<String, String> = HashMap::new();
    props.insert("v".to_string(), "1".to_string());
    props.insert("name".to_string(), hostname.to_string());
    let info = ServiceInfo::new(
        MDNS_SERVICE,
        &sanitized,
        &format!("pointerppt-{hostname}.local."),
        "",
        port,
        Some(props),
    )
    .map_err(std::io::Error::other)?;
    daemon.register(info).map_err(std::io::Error::other)
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct DiscoveredHost {
    pub name: String,
    pub host: String,
    pub port: u16,
}

/// Jelajahi host PointerPPT di jaringan yang sama (dipakai aplikasi Android).
pub fn browse(timeout: Duration) -> Vec<DiscoveredHost> {
    let Ok(daemon) = ServiceDaemon::new() else { return Vec::new() };
    let Ok(receiver) = daemon.browse(MDNS_SERVICE) else { return Vec::new() };
    let deadline = std::time::Instant::now() + timeout;
    let mut out: Vec<DiscoveredHost> = Vec::new();
    while std::time::Instant::now() < deadline {
        match receiver.recv_timeout(Duration::from_millis(300)) {
            Ok(ServiceEvent::ServiceResolved(info)) => {
                let name = info
                    .get_property_val_str("name")
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| info.get_hostname().trim_end_matches('.').to_string());
                if let Some(ip) = info.get_addresses().iter().next() {
                    let entry = DiscoveredHost {
                        name,
                        host: ip.to_string(),
                        port: info.get_port(),
                    };
                    if !out.iter().any(|h| h.host == entry.host && h.port == entry.port) {
                        out.push(entry);
                    }
                }
            }
            Ok(_) => continue,
            Err(_) => break,
        }
    }
    out
}
