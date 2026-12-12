//! Host Pointer PPT (Windows): menjalankan perintah remote secara nyata.
//!
//! Server HTTP(8787)+HTTPS(8788) menyajikan halaman remote dari `apps/web`
//! yang ter-embed, WebSocket `/ws`, pairing PIN, advertensi mDNS, dan klien
//! relay untuk mode internet. Semua keputusan eksekusi ada di sini; relay
//! hanya meneruskan frame.

pub mod discovery;
pub mod executor;
pub mod net;
pub mod qr;
pub mod relay_client;
pub mod server;
pub mod session;

use pointer_core::HostMsg;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc, Mutex, RwLock,
    },
    time::Instant,
};
use tokio::sync::broadcast;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HostConfig {
    /// URL relay kosong = mode relay mati (LAN/Tailscale tetap jalan).
    #[serde(default)]
    pub relay_url: String,
    /// HTTPS self-signed untuk gyro di browser HP.
    #[serde(default = "default_true")]
    pub https: bool,
}

fn default_true() -> bool {
    true
}

impl Default for HostConfig {
    fn default() -> Self {
        Self { relay_url: String::new(), https: true }
    }
}

pub fn config_path() -> Option<PathBuf> {
    dirs::config_dir().map(|d| d.join("PointerPPT").join("config.json"))
}

pub fn load_config() -> HostConfig {
    let Some(p) = config_path() else { return HostConfig::default() };
    let Ok(text) = std::fs::read_to_string(p) else { return HostConfig::default() };
    serde_json::from_str(&text).unwrap_or_default()
}

pub fn save_config(cfg: &HostConfig) {
    let Some(p) = config_path() else { return };
    if let Some(parent) = p.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(text) = serde_json::to_string_pretty(cfg) {
        let _ = std::fs::write(p, text);
    }
}

#[derive(Debug, Clone)]
pub enum HostEvent {
    PinPending { pin: String, device: String },
    PinCleared,
    ClientsChanged(usize),
}

#[derive(Debug, Clone)]
pub struct PendingPin {
    pub pin: String,
    pub device: String,
    pub expires: Instant,
}

pub type EventSink = Arc<dyn Fn(HostEvent) + Send + Sync>;

pub struct HostState {
    /// Token master dari QR. Berputar tiap start aplikasi / tombol ganti token.
    pub token: RwLock<String>,
    /// Token perangkat hasil pairing PIN (dicabut saat token master berganti).
    pub device_tokens: Mutex<HashSet<String>>,
    pub executor: Mutex<executor::Executor>,
    /// Dipanggil saat perintah laser overlay datang (desktop: tampilkan window).
    pub laser_sink: Arc<dyn Fn(bool) + Send + Sync>,
    pub on_event: EventSink,
    pub pending_pin: Mutex<Option<PendingPin>>,
    pub clients: AtomicUsize,
    pub ppt_active: AtomicBool,
    /// Kode ruang relay (6 digit, berganti tiap start). Tampil di konsol host.
    pub relay_code: RwLock<String>,
    pub device_name: String,
    pub config: RwLock<HostConfig>,
    ppt_tx: broadcast::Sender<HostMsg>,
}

impl HostState {
    pub fn new(
        laser_sink: Arc<dyn Fn(bool) + Send + Sync>,
        on_event: EventSink,
    ) -> Self {
        let (ppt_tx, _) = broadcast::channel(64);
        Self {
            token: RwLock::new(pointer_core::new_token()),
            device_tokens: Mutex::default(),
            executor: Mutex::new(executor::Executor::new()),
            laser_sink,
            on_event,
            pending_pin: Mutex::default(),
            clients: AtomicUsize::new(0),
            ppt_active: AtomicBool::new(false),
            relay_code: RwLock::new(pointer_core::new_code()),
            device_name: net::host_name(),
            config: RwLock::new(load_config()),
            ppt_tx,
        }
    }

    pub fn token(&self) -> String {
        self.token.read().map(|t| t.clone()).unwrap_or_default()
    }

    pub fn relay_code(&self) -> String {
        self.relay_code.read().map(|t| t.clone()).unwrap_or_default()
    }

    /// Generate token master baru; semua token perangkat lama ikut dicabut.
    pub fn rotate_token(&self) -> String {
        let t = pointer_core::new_token();
        if let Ok(mut cur) = self.token.write() {
            *cur = t.clone();
        }
        if let Ok(mut set) = self.device_tokens.lock() {
            set.clear();
        }
        t
    }

    pub fn rotate_relay_code(&self) -> String {
        let c = pointer_core::new_code();
        if let Ok(mut cur) = self.relay_code.write() {
            *cur = c.clone();
        }
        c
    }

    pub fn valid_token(&self, presented: &str) -> bool {
        if presented.is_empty() {
            return false;
        }
        if presented == self.token() {
            return true;
        }
        self.device_tokens.lock().map(|s| s.contains(presented)).unwrap_or(false)
    }

    pub fn clients(&self) -> usize {
        self.clients.load(Ordering::Relaxed)
    }

    pub fn ppt(&self) -> bool {
        self.ppt_active.load(Ordering::Relaxed)
    }

    pub fn subscribe_ppt(&self) -> broadcast::Receiver<HostMsg> {
        self.ppt_tx.subscribe()
    }

    pub fn set_ppt(&self, active: bool) {
        let prev = self.ppt_active.swap(active, Ordering::Relaxed);
        if prev != active {
            let _ = self.ppt_tx.send(HostMsg::Ppt { active });
        }
    }

    pub fn pending_pin(&self) -> Option<PendingPin> {
        let guard = self.pending_pin.lock().ok()?;
        guard.clone().filter(|p| p.expires > Instant::now())
    }
}
