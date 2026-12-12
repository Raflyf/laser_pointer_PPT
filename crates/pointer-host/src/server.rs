//! Server LAN: HTTP 8787 + HTTPS 8788 (self-signed, untuk gyro browser),
//! halaman remote ter-embed dari `apps/web`, WebSocket `/ws`, polling status PPT.

use crate::session::{handle_pipe, Pipe, SessionEvent};
use crate::{executor, HostState};
use axum::{
    body::Body,
    extract::{ws::WebSocketUpgrade, State},
    http::{header, StatusCode},
    response::Response,
    routing::get,
    Router,
};
use futures_util::{SinkExt, StreamExt};
use include_dir::{include_dir, Dir};
use pointer_core::{HTTPS_PORT, LAN_PORT};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;

static WEB: Dir = include_dir!("$CARGO_MANIFEST_DIR/../../apps/web");

pub fn router(state: Arc<HostState>) -> Router {
    Router::new()
        .route("/healthz", get(|| async { axum::Json(serde_json::json!({"ok": true})) }))
        .route("/ws", get(ws_handler))
        .fallback(static_file)
        .with_state(state)
}

async fn ws_handler(ws: WebSocketUpgrade, State(state): State<Arc<HostState>>) -> impl axum::response::IntoResponse {
    ws.max_message_size(64 * 1024)
        .max_frame_size(64 * 1024)
        .on_upgrade(move |socket| async move {
            let (mut sink, mut stream) = socket.split();
            let (inp_tx, inp_rx) = mpsc::channel::<SessionEvent>(128);
            let (out_tx, mut out_rx) = mpsc::channel::<String>(128);
            let writer = tokio::spawn(async move {
                while let Some(text) = out_rx.recv().await {
                    if sink.send(axum::extract::ws::Message::Text(text.into())).await.is_err() {
                        break;
                    }
                }
            });
            let reader = tokio::spawn(async move {
                while let Some(Ok(msg)) = stream.next().await {
                    let ev = match msg {
                        axum::extract::ws::Message::Text(t) => SessionEvent::Text(t.to_string()),
                        axum::extract::ws::Message::Close(_) => SessionEvent::Closed,
                        _ => continue,
                    };
                    if inp_tx.send(ev).await.is_err() {
                        break;
                    }
                }
                let _ = inp_tx.send(SessionEvent::Closed).await;
            });
            handle_pipe(Pipe { out: out_tx, inp: inp_rx }, state).await;
            writer.abort();
            reader.abort();
        })
}

async fn static_file(uri: axum::http::Uri) -> Response {
    let path = uri.path().trim_start_matches('/');
    let path = if path.is_empty() { "index.html" } else { path };
    let Some(file) = WEB.get_file(path) else {
        return (StatusCode::NOT_FOUND, "404").into_response_body();
    };
    let mime = match path.rsplit('.').next().unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "json" | "webmanifest" => "application/json; charset=utf-8",
        "png" => "image/png",
        "svg" => "image/svg+xml",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        _ => "application/octet-stream",
    };
    let cache = if path == "index.html" {
        "no-cache"
    } else {
        "public, max-age=86400"
    };
    let mut resp = Response::new(Body::from(file.contents().to_vec()));
    resp.headers_mut().insert(header::CONTENT_TYPE, mime.parse().unwrap());
    resp.headers_mut().insert(header::CACHE_CONTROL, cache.parse().unwrap());
    resp
}

trait IntoResponseBody {
    fn into_response_body(self) -> Response;
}
impl IntoResponseBody for (StatusCode, &'static str) {
    fn into_response_body(self) -> Response {
        let mut r = Response::new(Body::from(self.1));
        *r.status_mut() = self.0;
        r
    }
}

/// Jalankan server HTTP (+HTTPS bila aktif) dan pemantau status PowerPoint.
/// Blokir sampai salah satu listener mati; desktop menjalankannya di task.
pub async fn serve(state: Arc<HostState>) {
    // Polling status PPT adaptif: 3 dtk saat tak ada HP terhubung (hemat CPU idle),
    // 1 dtk saat presentasi sedang dikendalikan. Siaran hanya saat berubah.
    let poll_state = state.clone();
    tokio::spawn(async move {
        loop {
            poll_state.set_ppt(executor::ppt_active());
            let gap = if poll_state.clients() > 0 {
                Duration::from_secs(1)
            } else {
                Duration::from_secs(3)
            };
            tokio::time::sleep(gap).await;
        }
    });

    let _ = crate::discovery::advertise(&state.device_name, LAN_PORT);

    let app = router(state.clone());
    let http = tokio::spawn(async move {
        let listener = tokio::net::TcpListener::bind(("0.0.0.0", LAN_PORT)).await;
        match listener {
            Ok(l) => {
                eprintln!("PointerPPT HTTP  http://0.0.0.0:{LAN_PORT}/");
                let _ = axum::serve(l, app).await;
            }
            Err(e) => eprintln!("gagal bind HTTP {LAN_PORT}: {e}"),
        }
    });

    let https_on = state.config.read().map(|c| c.https).unwrap_or(true);
    if https_on {
        let app2 = router(state);
        tokio::spawn(async move {
            match tls_config().await {
                Ok(cfg) => {
                    eprintln!("PointerPPT HTTPS https://0.0.0.0:{HTTPS_PORT}/ (gyro browser)");
                    let addr: std::net::SocketAddr = ([0, 0, 0, 0], HTTPS_PORT).into();
                    let server = axum_server::bind_rustls(addr, cfg)
                        .serve(app2.into_make_service());
                    let _ = server.await;
                }
                Err(e) => eprintln!("HTTPS nonaktif: {e}"),
            }
        });
    }
    let _ = http.await;
}

async fn tls_config() -> Result<axum_server::tls_rustls::RustlsConfig, Box<dyn std::error::Error + Send + Sync>> {
    let mut sans: Vec<String> = vec!["localhost".to_string()];
    for ip in crate::net::all_ipv4() {
        sans.push(ip.to_string());
    }
    let certified = rcgen::generate_simple_self_signed(sans)?;
    // rcgen 0.14: CertifiedKey { cert, key_pair }; axum-server from_pem terima Vec<u8>.
    let pem = certified.cert.pem().into_bytes();
    let key = certified.signing_key.serialize_pem().into_bytes();
    Ok(axum_server::tls_rustls::RustlsConfig::from_pem(pem, key).await?)
}
