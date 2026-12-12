//! Klien relay: host menyambung keluar ke relay (wss), remote bergabung lewat
//! kode ruang yang sama. Frame diteruskan apa adanya ke `handle_pipe` yang sama
//! dengan jalur LAN — auth/PIN tetap diperiksa host.

use crate::session::{handle_pipe, Pipe, SessionEvent};
use futures_util::{SinkExt, StreamExt};
use pointer_core::{PEER_JOINED, PEER_LEFT};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

use crate::HostState;

/// Normalkan URL relay pengguna menjadi URL WebSocket siap sambung.
/// Terima: `relay.contoh`, `https://relay.contoh`, `wss://relay.contoh/ws`.
pub fn relay_ws_url(base: &str, code: &str) -> String {
    let mut b = base.trim().trim_end_matches('/').to_string();
    if !b.contains("://") {
        b = format!("https://{b}");
    }
    let b = b
        .replace("https://", "wss://")
        .replace("http://", "ws://");
    let b = if b.ends_with("/ws") { b } else { format!("{b}/ws") };
    format!("{b}?code={code}&role=host")
}

/// Loop tak hingga: sambung, layani sesi, sambung ulang dengan backoff.
pub async fn run(state: Arc<HostState>, url: String, code: String) {
    let mut backoff = Duration::from_secs(1);
    loop {
        let target = relay_ws_url(&url, &code);
        match connect(&target, state.clone()).await {
            Ok(()) => backoff = Duration::from_secs(1),
            Err(e) => eprintln!("relay: {e} (coba lagi {backoff:?})"),
        }
        tokio::time::sleep(backoff).await;
        backoff = (backoff * 2).min(Duration::from_secs(30));
        // Kode ruang bisa berganti dari konsol host.
        let current = state.relay_code();
        if current != code {
            eprintln!("relay: kode ruang berubah, sambung ulang");
            return;
        }
    }
}

async fn connect(url: &str, state: Arc<HostState>) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let mut req = url.into_client_request()?;
    req.headers_mut().insert("User-Agent", "PointerPPT-Host/2".parse()?);
    let (ws, _) = tokio_tungstenite::connect_async(req).await?;
    let (mut sink, mut stream) = ws.split();
    let (inp_tx, inp_rx) = mpsc::channel::<SessionEvent>(128);
    let (out_tx, mut out_rx) = mpsc::channel::<String>(128);

    let writer = tokio::spawn(async move {
        while let Some(text) = out_rx.recv().await {
            if sink.send(tokio_tungstenite::tungstenite::Message::Text(text.into())).await.is_err() {
                break;
            }
        }
    });
    let reader = tokio::spawn(async move {
        while let Some(Ok(msg)) = stream.next().await {
            let ev = match msg {
                tokio_tungstenite::tungstenite::Message::Text(t) if t == PEER_LEFT => SessionEvent::PeerLeft,
                tokio_tungstenite::tungstenite::Message::Text(t) if t == PEER_JOINED => SessionEvent::PeerJoined,
                tokio_tungstenite::tungstenite::Message::Text(t) => SessionEvent::Text(t.to_string()),
                tokio_tungstenite::tungstenite::Message::Close(_) => SessionEvent::Closed,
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
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_normalization() {
        assert_eq!(
            relay_ws_url("relay.contoh", "123456"),
            "wss://relay.contoh/ws?code=123456&role=host"
        );
        assert_eq!(
            relay_ws_url("https://relay.contoh/", "123456"),
            "wss://relay.contoh/ws?code=123456&role=host"
        );
        assert_eq!(
            relay_ws_url("wss://relay.contoh/ws", "123456"),
            "wss://relay.contoh/ws?code=123456&role=host"
        );
        assert_eq!(
            relay_ws_url("http://192.168.1.2:8787", "123456"),
            "ws://192.168.1.2:8787/ws?code=123456&role=host"
        );
    }
}
