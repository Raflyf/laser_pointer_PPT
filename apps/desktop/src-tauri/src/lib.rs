//! Pointer PPT — aplikasi host desktop (Windows) & remote Android (Tauri).
//!
//! Desktop: server LAN/HTTPS + relay + mDNS + tray + overlay laser.
//! Android: hanya UI remote (pindai QR / kode manual / cari Wi-Fi), tanpa server.

use pointer_core::{lan_url, relay_payload, HTTPS_PORT, LAN_PORT};
use pointer_host::{
    discovery, executor::Executor, net, qr, relay_client, server, HostConfig, HostEvent, HostState,
};
use serde::Serialize;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
#[cfg(not(any(target_os = "android", target_os = "ios")))]
use tauri::menu::{MenuBuilder, MenuItem};
#[cfg(not(any(target_os = "android", target_os = "ios")))]
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager};
#[cfg(not(any(target_os = "android", target_os = "ios")))]
use tauri::{PhysicalPosition, PhysicalSize};

pub struct AppState {
    pub host: Arc<HostState>,
    pub relay_task: Mutex<Option<tauri::async_runtime::JoinHandle<()>>>,
    /// Dipegang bersama oleh sink laser, thread kursor, dan menu tray.
    pub laser_on: Arc<AtomicBool>,
}

#[derive(Serialize)]
struct ModeLink {
    label: String,
    url: String,
    payload: String,
    qr_svg: String,
}

#[derive(Serialize)]
struct PairingInfo {
    name: String,
    lan: Option<ModeLink>,
    tailscale: Option<ModeLink>,
    relay: ModeLink,
    relay_configured: bool,
    relay_url: String,
    code: String,
    pin: Option<PinInfo>,
    ppt: bool,
    clients: usize,
    https: bool,
}

#[derive(Serialize)]
struct PinInfo {
    pin: String,
    device: String,
}

fn mode_link(label: &str, url: &str, payload: &str) -> ModeLink {
    ModeLink {
        label: label.to_string(),
        url: url.to_string(),
        payload: payload.to_string(),
        qr_svg: qr::svg_for(payload),
    }
}

#[tauri::command]
fn pairing_info(state: tauri::State<'_, AppState>) -> PairingInfo {
    let host = &state.host;
    let token = host.token();
    let cfg = host.config.read().map(|c| c.clone()).unwrap_or_default();
    let port = if cfg.https { HTTPS_PORT } else { LAN_PORT };

    let lan = net::lan_ip().map(|ip| {
        let url = lan_url(&ip.to_string(), port, &token, cfg.https);
        mode_link("Wi-Fi lokal", &url, &url)
    });
    let tailscale = net::tailscale_ip().map(|ip| {
        let url = lan_url(&ip.to_string(), port, &token, cfg.https);
        mode_link("Tailscale / VPN", &url, &url)
    });
    let relay_url = cfg.relay_url.trim().to_string();
    let code = host.relay_code();
    let ws = relay_client::relay_ws_url(&relay_url, &code);
    let relay = mode_link("Internet (relay)", &relay_url, &relay_payload(&ws, &code, &token));

    PairingInfo {
        name: host.device_name.clone(),
        lan,
        tailscale,
        relay,
        relay_configured: !relay_url.is_empty(),
        relay_url,
        code,
        pin: host.pending_pin().map(|p| PinInfo { pin: p.pin, device: p.device }),
        ppt: host.ppt(),
        clients: host.clients(),
        https: cfg.https,
    }
}

#[tauri::command]
fn rotate_token(state: tauri::State<'_, AppState>) -> String {
    state.host.rotate_token()
}

#[tauri::command]
fn rotate_relay_code(state: tauri::State<'_, AppState>) -> String {
    let code = state.host.rotate_relay_code();
    // Sambung ulang relay dengan kode baru secepatnya.
    let url = state.host.config.read().map(|c| c.relay_url.clone()).unwrap_or_default();
    start_relay(&state, &url);
    code
}

#[tauri::command]
fn deny_pin(state: tauri::State<'_, AppState>) {
    if let Ok(mut slot) = state.host.pending_pin.lock() {
        *slot = None;
    }
}

#[tauri::command]
fn set_relay_url(state: tauri::State<'_, AppState>, url: String) {
    let url = url.trim().trim_end_matches('/').to_string();
    {
        let mut cfg = state.host.config.write().unwrap();
        cfg.relay_url = url.clone();
        pointer_host::save_config(&cfg);
    }
    start_relay(&state, &url);
}

#[tauri::command]
fn set_https(state: tauri::State<'_, AppState>, enabled: bool) {
    let mut cfg: HostConfig = state.host.config.write().unwrap().clone();
    cfg.https = enabled;
    pointer_host::save_config(&cfg);
    if let Ok(mut cur) = state.host.config.write() {
        cur.https = enabled;
    }
    // HTTPS dibaca saat start server; perubahan penuh berlaku setelah dibuka ulang.
}

#[tauri::command]
async fn discover_hosts() -> Result<Vec<discovery::DiscoveredHost>, String> {
    Ok(tauri::async_runtime::spawn_blocking(|| discovery::browse(std::time::Duration::from_secs(3)))
        .await
        .unwrap_or_default())
}

fn start_relay(state: &AppState, url: &str) {
    let url = url.trim().to_string();
    let old = state.relay_task.lock().ok().and_then(|mut s| s.take());
    if let Some(h) = old {
        h.abort();
    }
    if url.is_empty() {
        return;
    }
    let host = state.host.clone();
    let code = host.relay_code();
    let handle = tauri::async_runtime::spawn(async move {
        relay_client::run(host, url, code).await;
    });
    if let Ok(mut slot) = state.relay_task.lock() {
        *slot = Some(handle);
    }
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn laser_sink_for(app: AppHandle, laser_flag: Arc<AtomicBool>) -> Arc<dyn Fn(bool) + Send + Sync> {
    Arc::new(move |on: bool| {
        laser_flag.store(on, Ordering::Relaxed);
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            if let Some(win) = app.get_webview_window("laser") {
                if on {
                    let _ = win.set_ignore_cursor_events(true);
                    let _ = win.show();
                    let _ = win.set_always_on_top(true);
                } else {
                    let _ = win.hide();
                }
            }
        });
    })
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn size_laser_window(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("laser") {
        if let Ok(Some(mon)) = win.current_monitor() {
            let _ = win.set_position(PhysicalPosition::new(mon.position().x, mon.position().y));
            let _ = win.set_size(PhysicalSize::new(mon.size().width, mon.size().height));
        }
        let _ = win.set_ignore_cursor_events(true);
    }
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn cursor_follow_thread(app: AppHandle, laser_flag: Arc<AtomicBool>) {
    tauri::async_runtime::spawn(async move {
        let mut ex = Executor::new();
        let mut last = (-1i32, -1i32);
        loop {
            // Saat laser mati: bangun hanya 5x/detik untuk mengecek flag (CPU ~0).
            // Saat menyala: 30fps dan eval hanya bila posisi berubah.
            if !laser_flag.load(Ordering::Relaxed) {
                last = (-1, -1);
                tokio::time::sleep(std::time::Duration::from_millis(200)).await;
                continue;
            }
            let (x, y) = ex.location();
            if (x, y) != last {
                last = (x, y);
                if let Some(win) = app.get_webview_window("laser") {
                    let (ox, oy) = win.outer_position().map(|p| (p.x, p.y)).unwrap_or((0, 0));
                    let _ = win.eval(&format!("window.__laser && window.__laser({}, {})", x - ox, y - oy));
                }
            }
            tokio::time::sleep(std::time::Duration::from_millis(33)).await;
        }
    });
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn build_tray(app: &mut tauri::App) -> tauri::Result<()> {
    let show = MenuItem::with_id(app, "show", "Tampilkan Panel", true, None::<&str>)?;
    let laser = MenuItem::with_id(app, "laser", "Laser Layar: Nyala/Mati", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Keluar dari PointerPPT", true, None::<&str>)?;
    let menu = MenuBuilder::new(app).items(&[&show, &laser, &quit]).build()?;
    let _tray = TrayIconBuilder::new()
        .icon(app.default_window_icon().expect("ikon aplikasi dari bundle").clone())
        .menu(&menu)
        .tooltip("Pointer PPT — klik untuk panel")
        .on_menu_event(|app, event| match event.id().as_ref() {
            "show" => show_main(app),
            "laser" => {
                if let Some(st) = app.try_state::<AppState>() {
                    let cur = st.laser_on.load(Ordering::Relaxed);
                    (st.host.laser_sink)(!cur);
                }
            }
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main(tray.app_handle());
            }
        })
        .build(app)?;
    Ok(())
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.set_focus();
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    #[allow(unused_mut)]
    let mut builder = tauri::Builder::default();
    // Plugin barcode-scanner hanya ada di mobile; desktop tidak mendaftarkannya
    // (tombol pindai di UI hanya tampil di Android).
    #[cfg(any(target_os = "android", target_os = "ios"))]
    {
        builder = builder.plugin(tauri_plugin_barcode_scanner::init());
    }

    builder
        .invoke_handler(tauri::generate_handler![
            pairing_info,
            rotate_token,
            rotate_relay_code,
            deny_pin,
            set_relay_url,
            set_https,
            discover_hosts
        ])
        .setup(|app| {
            let handle = app.handle().clone();
            let laser_flag = Arc::new(AtomicBool::new(false));

            #[cfg(not(any(target_os = "android", target_os = "ios")))]
            {
                let evt_handle = handle.clone();
                let on_event: pointer_host::EventSink = Arc::new(move |ev: HostEvent| {
                    let (name, payload) = match ev {
                        HostEvent::PinPending { pin, device } => {
                            ("host://pin-pending", serde_json::json!({"pin": pin, "device": device}))
                        }
                        HostEvent::PinCleared => ("host://pin-cleared", serde_json::json!({})),
                        HostEvent::ClientsChanged(n) => {
                            ("host://clients", serde_json::json!({"clients": n}))
                        }
                    };
                    let _ = evt_handle.emit(name, payload.to_string());
                });
                let host = Arc::new(HostState::new(
                    laser_sink_for(handle.clone(), laser_flag.clone()),
                    on_event,
                ));
                let relay_url = host.config.read().map(|c| c.relay_url.clone()).unwrap_or_default();
                let state = AppState {
                    host: host.clone(),
                    relay_task: Mutex::new(None),
                    laser_on: laser_flag.clone(),
                };
                app.manage(state);

                size_laser_window(&handle);
                cursor_follow_thread(handle.clone(), laser_flag.clone());
                start_relay(app.state::<AppState>().inner(), &relay_url);
                let host_srv = host.clone();
                tauri::async_runtime::spawn(async move {
                    server::serve(host_srv).await;
                });
                build_tray(app)?;
            }

            #[cfg(any(target_os = "android", target_os = "ios"))]
            {
                let host = Arc::new(HostState::new(Arc::new(|_| {}), Arc::new(|_| {})));
                app.manage(AppState {
                    host,
                    relay_task: Mutex::new(None),
                    laser_on: laser_flag.clone(),
                });
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            #[cfg(not(any(target_os = "android", target_os = "ios")))]
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                if window.label() == "main" {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            let _ = (window, event);
        })
        .run(tauri::generate_context!())
        .expect("error saat menjalankan Pointer PPT");
}
