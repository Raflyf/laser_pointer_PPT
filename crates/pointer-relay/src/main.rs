//! Relay Pointer PPT.
//!
//! Model: `?code=NNNNNN&role=host|remote`. Relay memasangkan satu host + satu
//! remote per kode, lalu meneruskan frame teks apa adanya (auth token tetap
//! diperiksa host di dalam payload). Relay buta terhadap isi — tidak ada log,
//! tidak ada penyimpanan. Kode ruang kedaluwarsa setelah 30 menit sepi.
//!
//! Jalankan: `pointer-relay` (env `PORT`, default 8787) di VPS/Fly/Render/Docker.

use axum::{
    extract::{Query, WebSocketUpgrade},
    response::{IntoResponse, Json},
    routing::get,
    Router,
};
use futures_util::{SinkExt, StreamExt};
use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::{mpsc, Mutex};

type Tx = mpsc::UnboundedSender<String>;

struct Room {
    host: Option<Tx>,
    remote: Option<Tx>,
    touched: Instant,
}

struct Rooms(Mutex<HashMap<String, Room>>);

const MAX_ROOMS: usize = 512;
const ROOM_TTL: Duration = Duration::from_secs(30 * 60);
/// Frame kontrol internal agar host mereset sesi tanpa memutus WS relay.
const PEER_LEFT: &str = "__pointerppt_peer_left__";
const PEER_JOINED: &str = "__pointerppt_peer_joined__";

#[tokio::main]
async fn main() {
    let port: u16 = std::env::var("PORT").ok().and_then(|v| v.parse().ok()).unwrap_or(8787);
    let rooms = Arc::new(Rooms(Mutex::new(HashMap::new())));

    let sweeper = rooms.clone();
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(60));
        loop {
            tick.tick().await;
            let mut map = sweeper.0.lock().await;
            map.retain(|_, r| r.touched.elapsed() < ROOM_TTL);
        }
    });

    let app = Router::new()
        .route("/", get(|| async { "PointerPPT relay. Pasangkan lewat kode QR dari aplikasi host." }))
        .route("/healthz", get(|| async { Json(serde_json::json!({"ok": true})) }))
        .route("/ws", get(ws_handler))
        .with_state(rooms);

    let addr = format!("0.0.0.0:{port}");
    eprintln!("pointer-relay listen {addr}");
    let listener = tokio::net::TcpListener::bind(&addr).await.expect("bind relay");
    axum::serve(listener, app).await.expect("serve relay");
}

async fn ws_handler(
    ws: WebSocketUpgrade,
    Query(q): Query<HashMap<String, String>>,
    axum::extract::State(rooms): axum::extract::State<Arc<Rooms>>,
) -> impl IntoResponse {
    let code = q.get("code").cloned().unwrap_or_default();
    let role = q.get("role").cloned().unwrap_or_default();
    let valid = code.len() == 6
        && code.chars().all(|c| c.is_ascii_digit())
        && (role == "host" || role == "remote");
    if !valid {
        return (axum::http::StatusCode::BAD_REQUEST, "param code/role tidak valid").into_response();
    }
    ws.max_message_size(64 * 1024)
        .max_frame_size(64 * 1024)
        .on_upgrade(move |socket| handle(socket, rooms, code, role))
}

async fn handle(socket: axum::extract::ws::WebSocket, rooms: Arc<Rooms>, code: String, role: String) {
    let (mut sink, mut stream) = socket.split();
    let (tx, mut rx) = mpsc::unbounded_channel::<String>();
    let is_host = role == "host";

    {
        let mut map = rooms.0.lock().await;
        if !map.contains_key(&code) {
            if map.len() >= MAX_ROOMS {
                let _ = sink.send(axum::extract::ws::Message::Text("relay penuh".into())).await;
                return;
            }
            map.insert(code.clone(), Room { host: None, remote: None, touched: Instant::now() });
        }
        let room = map.get_mut(&code).unwrap();
        room.touched = Instant::now();
        let slot = if is_host { &mut room.host } else { &mut room.remote };
        if slot.is_some() {
            let _ = sink.send(axum::extract::ws::Message::Text("ruang sudah ditempati peran ini".into())).await;
            return;
        }
        *slot = Some(tx.clone());
        // Beri tahu lawan bahwa peer sudah gabung (host memulai sesi baru).
        let peer_tx = if is_host { room.remote.clone() } else { room.host.clone() };
        if let Some(p) = peer_tx {
            let _ = p.send(PEER_JOINED.to_string());
        }
        let _ = tx.send(PEER_JOINED.to_string());
    }

    // Penerus keluar: mpsc -> socket.
    let writer = tokio::spawn(async move {
        while let Some(text) = rx.recv().await {
            if sink.send(axum::extract::ws::Message::Text(text.into())).await.is_err() {
                break;
            }
        }
    });

    // Penerus masuk: socket -> peer.
    while let Some(Ok(msg)) = stream.next().await {
        if let axum::extract::ws::Message::Text(text) = msg {
            let peer = {
                let mut map = rooms.0.lock().await;
                match map.get_mut(&code) {
                    Some(room) => {
                        room.touched = Instant::now();
                        if is_host { room.remote.clone() } else { room.host.clone() }
                    }
                    None => None,
                }
            };
            if let Some(p) = peer {
                let _ = p.send(text.to_string());
            }
            // Frame dari peran ini belum punya lawan: dibuang (remote ngetik sebelum host gabung).
        }
    }

    writer.abort();
    let mut map = rooms.0.lock().await;
    if let Some(room) = map.get_mut(&code) {
        let (slot, peer) = if is_host {
            (room.host.take(), room.remote.clone())
        } else {
            (room.remote.take(), room.host.clone())
        };
        drop(slot);
        if let Some(p) = peer {
            let _ = p.send(PEER_LEFT.to_string());
        }
        if room.host.is_none() && room.remote.is_none() {
            map.remove(&code);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type Ws = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

    async fn next_text(s: &mut Ws) -> String {
        loop {
            let m = s.next().await.unwrap().unwrap();
            if let tokio_tungstenite::tungstenite::Message::Text(t) = m {
                if t.as_str() != PEER_JOINED {
                    return t.to_string();
                }
            }
        }
    }

    async fn free_port() -> u16 {
        tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap().local_addr().unwrap().port()
    }

    #[test]
    fn room_ttl_sanity() {
        assert_eq!(ROOM_TTL.as_secs(), 1800);
    }

    #[tokio::test]
    async fn forwards_between_host_and_remote_only_same_code() {
        let port = free_port().await;
        let rooms = Arc::new(Rooms(Mutex::new(HashMap::new())));
        let app = Router::new().route("/ws", get(ws_handler)).with_state(rooms);
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await.unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        tokio::time::sleep(Duration::from_millis(100)).await;

        let url = |code: &str, role: &str| format!("ws://127.0.0.1:{port}/ws?code={code}&role={role}");
        let (mut host, _) = tokio_tungstenite::connect_async(url("123456", "host")).await.unwrap();
        let (mut remote, _) = tokio_tungstenite::connect_async(url("123456", "remote")).await.unwrap();
        let (mut stranger, _) = tokio_tungstenite::connect_async(url("999999", "remote")).await.unwrap();

        remote.send(tokio_tungstenite::tungstenite::Message::Text("halo-host".into())).await.unwrap();
        assert_eq!(next_text(&mut host).await, "halo-host");
        host.send(tokio_tungstenite::tungstenite::Message::Text("halo-remote".into())).await.unwrap();
        assert_eq!(next_text(&mut remote).await, "halo-remote");

        // Kode lain tidak menerima apa pun.
        stranger.send(tokio_tungstenite::tungstenite::Message::Text("asing".into())).await.unwrap();
        let r = tokio::time::timeout(Duration::from_millis(200), next_text(&mut host)).await;
        assert!(r.is_err(), "frame kode lain bocor ke host");
    }
}
