//! Protokol Pointer PPT v1 — dipakai host (Rust), relay (opaque), dan remote (web/Android).
//!
//! Prinsip: host adalah satu-satunya pengeksekusi. Klien hanya mengirim *niat*
//! (move/click/key/laser), tidak pernah perintah sistem. Token wajib di frame pertama.

use serde::{Deserialize, Serialize};

pub const PROTOCOL_VERSION: u32 = 1;
pub const LAN_PORT: u16 = 8787;
pub const HTTPS_PORT: u16 = 8788;
pub const MDNS_SERVICE: &str = "_pointerppt._tcp";
/// Frame kontrol internal relay (tidak pernah dikirim remote).
pub const PEER_LEFT: &str = "__pointerppt_peer_left__";
pub const PEER_JOINED: &str = "__pointerppt_peer_joined__";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Btn {
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SlideKey {
    Next,
    Prev,
    Esc,
    F5,
    Black,
    White,
    LaserPpt,
    Home,
    End,
    VolUp,
    VolDown,
    Mute,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "k", rename_all = "snake_case")]
pub enum Command {
    /// Gerakan relatif piksel (sudah diskalakan klien; host clamp).
    Move { dx: i32, dy: i32 },
    Click { btn: Btn },
    Down { btn: Btn },
    Up { btn: Btn },
    /// Scroll vertikal satuan wheel (host clamp -300..300).
    Scroll { dy: i32 },
    Key { key: SlideKey },
    /// Laser overlay layar penuh mengikuti kursor OS.
    Laser { on: bool },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum ClientMsg {
    /// Frame pertama: token master (dari QR) atau token perangkat (dari PIN pairing).
    Auth { token: String, device: String },
    /// Minta pairing PIN (jalur mDNS/manual tanpa QR).
    PinStart { device: String },
    /// Konfirmasi PIN yang sama dengan yang tampil di laptop.
    PinOk { pin: String },
    Cmd(Command),
    Ping,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum HostMsg {
    Ready {
        name: String,
        /// Token perangkat bila pairing via PIN (simpan untuk reconnect).
        #[serde(skip_serializing_if = "Option::is_none", default)]
        token: Option<String>,
        ppt: bool,
    },
    /// PIN tampil di laptop & di HP — pengguna membandingkan, lalu HP kirim PinOk.
    PinWait { pin: String },
    Ppt { active: bool },
    Laser { on: bool },
    Pong,
    Err { msg: String },
}

impl ClientMsg {
    pub fn encode(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }
    pub fn decode(s: &str) -> Option<Self> {
        serde_json::from_str(s).ok()
    }
}

impl HostMsg {
    pub fn encode(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }
    pub fn decode(s: &str) -> Option<Self> {
        serde_json::from_str(s).ok()
    }
}

// ---------------------------------------------------------------- token/PIN

fn rand_u64() -> u64 {
    rand::random::<u64>()
}

/// 192-bit token URL-safe (24 byte acak -> base64url manual tanpa dependensi).
pub fn new_token() -> String {
    let mut buf = [0u8; 24];
    for (i, b) in buf.iter_mut().enumerate() {
        *b = (rand_u64() >> (i % 8 * 8)) as u8;
        for _ in 0..5 {
            *b = (*b).wrapping_mul(167).wrapping_add((rand_u64() & 0xff) as u8);
        }
    }
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity(32);
    for chunk in buf.chunks(3) {
        let n = ((chunk[0] as u32) << 16)
            | ((*chunk.get(1).unwrap_or(&0) as u32) << 8)
            | (*chunk.get(2).unwrap_or(&0) as u32);
        out.push(ALPHABET[(n >> 18) as usize & 63] as char);
        out.push(ALPHABET[(n >> 12) as usize & 63] as char);
        if chunk.len() > 1 {
            out.push(ALPHABET[(n >> 6) as usize & 63] as char);
        }
        if chunk.len() > 2 {
            out.push(ALPHABET[n as usize & 63] as char);
        }
    }
    out
}

/// Kode 6 digit (PIN pairing / kode ruang relay).
pub fn new_code() -> String {
    format!("{:06}", 100_000 + (rand_u64() % 900_000))
}

// ---------------------------------------------------------------- payload QR

/// URL browser untuk QR LAN/Tailscale. `secure=true` -> port HTTPS (gyro di browser).
pub fn lan_url(host: &str, port: u16, token: &str, secure: bool) -> String {
    let scheme = if secure { "https" } else { "http" };
    format!("{scheme}://{host}:{port}/?k={token}")
}

/// Payload QR mode relay (dipindai di dalam aplikasi Android / diuraikan web).
pub fn relay_payload(relay_wss: &str, code: &str, token: &str) -> String {
    format!("pointerppt://relay?u={relay_wss}&code={code}&k={token}")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JoinTarget {
    /// Buka URL ini / sambung WS ke host yang sama.
    Lan { http_url: String, ws_host: String, port: u16, token: String, secure: bool },
    Relay { wss_url: String, code: String, token: String },
}

/// Uraikan isi QR (URL http(s) dari kamera HP, atau pointerppt:// dari aplikasi).
pub fn parse_join(raw: &str) -> Option<JoinTarget> {
    let raw = raw.trim();
    if let Some(rest) = raw.strip_prefix("pointerppt://relay") {
        let q = rest.strip_prefix('?')?;
        let (mut u, mut code, mut k) = (None, None, None);
        for pair in q.split('&') {
            let (key, val) = pair.split_once('=')?;
            match key {
                "u" => u = Some(percent_decode(val)),
                "code" => code = Some(val.to_string()),
                "k" => k = Some(val.to_string()),
                _ => {}
            }
        }
        return Some(JoinTarget::Relay {
            wss_url: u?,
            code: code?,
            token: k?,
        });
    }
    let (secure, rest) = if let Some(r) = raw.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = raw.strip_prefix("http://") {
        (false, r)
    } else {
        return None;
    };
    let (hostport, query) = rest.split_once('?')?;
    let hostport = hostport.split('/').next()?;
    let (host, port) = match hostport.rsplit_once(':') {
        Some((h, p)) => (h.to_string(), p.parse::<u16>().ok()?),
        None => (hostport.to_string(), if secure { HTTPS_PORT } else { LAN_PORT }),
    };
    let token = query
        .split('&')
        .find_map(|p| p.strip_prefix("k="))?
        .to_string();
    Some(JoinTarget::Lan {
        http_url: raw.to_string(),
        ws_host: host,
        port,
        token,
        secure,
    })
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

// ---------------------------------------------------------------- tests

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_shape_and_variety() {
        let a = new_token();
        let b = new_token();
        assert_eq!(a.len(), 32, "token harus 32 char: {a}");
        assert!(a.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'));
        assert_ne!(a, b);
        let c1 = new_code();
        assert_eq!(c1.len(), 6);
        assert!(c1.chars().all(|c| c.is_ascii_digit()));
    }

    #[test]
    fn lan_roundtrip() {
        let url = lan_url("192.168.1.5", LAN_PORT, "tok123", false);
        match parse_join(&url).unwrap() {
            JoinTarget::Lan { ws_host, port, token, secure, .. } => {
                assert_eq!(ws_host, "192.168.1.5");
                assert_eq!(port, LAN_PORT);
                assert_eq!(token, "tok123");
                assert!(!secure);
            }
            other => panic!("salah target: {other:?}"),
        }
        let url = lan_url("100.64.0.2", HTTPS_PORT, "tok123", true);
        match parse_join(&url).unwrap() {
            JoinTarget::Lan { secure, port, .. } => assert!(secure && port == HTTPS_PORT),
            other => panic!("salah target: {other:?}"),
        }
    }

    #[test]
    fn relay_roundtrip_percent() {
        let p = relay_payload("wss://relay.contoh/ws", "482913", "tok123");
        match parse_join(&p).unwrap() {
            JoinTarget::Relay { wss_url, code, token } => {
                assert_eq!(wss_url, "wss://relay.contoh/ws");
                assert_eq!(code, "482913");
                assert_eq!(token, "tok123");
            }
            other => panic!("salah target: {other:?}"),
        }
    }

    #[test]
    fn cmd_json_stable() {
        let m = ClientMsg::Cmd(Command::Key { key: SlideKey::Next });
        let s = m.encode();
        assert!(s.contains("\"key\":\"next\""), "{s}");
        assert_eq!(ClientMsg::decode(&s), Some(m));
        let h = HostMsg::Ready { name: "PC".into(), token: Some("x".into()), ppt: true };
        assert_eq!(HostMsg::decode(&h.encode()), Some(h));
        assert_eq!(ClientMsg::decode("bukan json"), None);
        assert_eq!(parse_join("https://contoh.com/"), None, "tanpa token harus ditolak");
    }
}
