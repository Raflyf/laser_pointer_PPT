//! Sesi satu remote: auth token / pairing PIN, lalu eksekusi perintah.
//! Transport apa pun (WS LAN langsung, atau pipa relay) masuk sebagai
//! channel `SessionEvent` — logika auth & eksekusi hanya satu tempat.

use crate::{HostEvent, HostState, PendingPin};
use pointer_core::{ClientMsg, Command, HostMsg};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{broadcast, mpsc};

#[derive(Debug, Clone)]
pub enum SessionEvent {
    Text(String),
    PeerJoined,
    PeerLeft,
    Closed,
}

pub struct Pipe {
    pub out: mpsc::Sender<String>,
    pub inp: mpsc::Receiver<SessionEvent>,
}

const AUTH_TIMEOUT: Duration = Duration::from_secs(10);
const PIN_TIMEOUT: Duration = Duration::from_secs(120);
const PIN_TTL: Duration = Duration::from_secs(120);
/// Batas laju perintah per sesi (frame gerak berlebih digugurkan, bukan ditumpuk).
const MIN_CMD_GAP: Duration = Duration::from_millis(4);

#[derive(PartialEq)]
enum SessionEnd {
    PeerLeft,
    Closed,
}

pub async fn handle_pipe(mut pipe: Pipe, state: Arc<HostState>) {
    let mut auth_attempts = 0u32;
    'outer: loop {
        // --- fase tunggu auth / pin-start ---
        let first = match tokio::time::timeout(AUTH_TIMEOUT, pipe.inp.recv()).await {
            Ok(ev) => ev,
            Err(_) => return, // diam terlalu lama sebelum auth: putus.
        };
        let Some(ev) = first else { return };
        let text = match ev {
            SessionEvent::Closed => return,
            SessionEvent::PeerLeft | SessionEvent::PeerJoined => continue 'outer,
            SessionEvent::Text(t) => t,
        };
        let Some(msg) = ClientMsg::decode(&text) else {
            auth_attempts += 1;
            if auth_attempts >= 3 {
                return;
            }
            continue 'outer;
        };

        let device = match msg {
            ClientMsg::Auth { token, device: _ } => {
                if state.valid_token(&token) {
                    let _ = pipe.out.send(HostMsg::Ready {
                        name: state.device_name.clone(),
                        token: None,
                        ppt: state.ppt(),
                    }.encode()).await;
                    if run_session(&mut pipe, &state).await == SessionEnd::Closed {
                        return;
                    }
                    continue 'outer;
                }
                auth_attempts += 1;
                let _ = pipe.out.send(HostMsg::Err { msg: "token tidak cocok".into() }.encode()).await;
                if auth_attempts >= 3 {
                    return;
                }
                continue 'outer;
            }
            ClientMsg::PinStart { device } => {
                let pin = pointer_core::new_code();
                let pending = PendingPin {
                    pin: pin.clone(),
                    device: device.clone(),
                    expires: Instant::now() + PIN_TTL,
                };
                if let Ok(mut slot) = state.pending_pin.lock() {
                    *slot = Some(pending);
                }
                (state.on_event)(HostEvent::PinPending { pin: pin.clone(), device: device.clone() });
                let _ = pipe.out.send(HostMsg::PinWait { pin }.encode()).await;
                device
            }
            _ => continue 'outer,
        };

        // --- fase tunggu konfirmasi PIN ---
        let confirmed = wait_pin_confirm(&mut pipe, &state).await;
        match confirmed {
            PinOutcome::Confirmed(device_token) => {
                let _ = pipe.out.send(HostMsg::Ready {
                    name: state.device_name.clone(),
                    token: Some(device_token),
                    ppt: state.ppt(),
                }.encode()).await;
                if run_session(&mut pipe, &state).await == SessionEnd::Closed {
                    return;
                }
            }
            PinOutcome::PeerLeft => continue 'outer,
            PinOutcome::Closed | PinOutcome::Timeout => {
                clear_pin(&state);
                if matches!(confirmed, PinOutcome::Closed) {
                    return;
                }
                continue 'outer;
            }
            PinOutcome::Denied => {
                clear_pin(&state);
                let _ = pipe.out.send(HostMsg::Err { msg: "PIN ditolak / kedaluwarsa".into() }.encode()).await;
                continue 'outer;
            }
        }
        let _ = device;
    }
}

enum PinOutcome {
    Confirmed(String),
    Denied,
    PeerLeft,
    Closed,
    Timeout,
}

async fn wait_pin_confirm(pipe: &mut Pipe, state: &Arc<HostState>) -> PinOutcome {
    let deadline = tokio::time::sleep(PIN_TIMEOUT);
    tokio::pin!(deadline);
    loop {
        tokio::select! {
            _ = &mut deadline => return PinOutcome::Timeout,
            ev = pipe.inp.recv() => {
                match ev {
                    None => return PinOutcome::Closed,
                    Some(SessionEvent::Closed) => return PinOutcome::Closed,
                    Some(SessionEvent::PeerLeft) => return PinOutcome::PeerLeft,
                    Some(SessionEvent::PeerJoined) => continue,
                    Some(SessionEvent::Text(t)) => {
                        let Some(ClientMsg::PinOk { pin }) = ClientMsg::decode(&t) else { continue };
                        let expected = state.pending_pin.lock().ok()
                            .and_then(|g| g.as_ref().filter(|p| p.expires > Instant::now()).map(|p| p.pin.clone()));
                        return match expected {
                            Some(exp) if exp == pin => {
                                let dev_token = pointer_core::new_token();
                                if let Ok(mut set) = state.device_tokens.lock() {
                                    set.insert(dev_token.clone());
                                }
                                PinOutcome::Confirmed(dev_token)
                            }
                            _ => PinOutcome::Denied,
                        };
                    }
                }
            }
        }
    }
}

fn clear_pin(state: &HostState) {
    if let Ok(mut slot) = state.pending_pin.lock() {
        if slot.take().is_some() {
            (state.on_event)(HostEvent::PinCleared);
        }
    }
}

async fn run_session(pipe: &mut Pipe, state: &Arc<HostState>) -> SessionEnd {
    state.clients.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    (state.on_event)(HostEvent::ClientsChanged(state.clients()));
    let mut ppt_rx: broadcast::Receiver<HostMsg> = state.subscribe_ppt();
    let mut last_cmd = Instant::now() - MIN_CMD_GAP;

    let end = loop {
        tokio::select! {
            biased;
            ev = pipe.inp.recv() => {
                match ev {
                    None => break SessionEnd::Closed,
                    Some(SessionEvent::Closed) => break SessionEnd::Closed,
                    Some(SessionEvent::PeerLeft) => break SessionEnd::PeerLeft,
                    Some(SessionEvent::PeerJoined) => continue,
                    Some(SessionEvent::Text(t)) => {
                        let Some(msg) = ClientMsg::decode(&t) else { continue };
                        match msg {
                            ClientMsg::Ping => {
                                let _ = pipe.out.send(HostMsg::Pong.encode()).await;
                            }
                            ClientMsg::Cmd(cmd) => {
                                let now = Instant::now();
                                if now.duration_since(last_cmd) < MIN_CMD_GAP
                                    && matches!(cmd, Command::Move { .. }) {
                                    continue;
                                }
                                last_cmd = now;
                                exec_cmd(state, &cmd);
                            }
                            _ => {}
                        }
                    }
                }
            }
            ppt = ppt_rx.recv() => {
                if let Ok(m) = ppt {
                    if pipe.out.send(m.encode()).await.is_err() {
                        break SessionEnd::Closed;
                    }
                }
            }
        }
    };

    if let Ok(mut ex) = state.executor.lock() {
        ex.release_all();
    }
    state.clients.fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
    (state.on_event)(HostEvent::ClientsChanged(state.clients()));
    end
}

fn exec_cmd(state: &HostState, cmd: &Command) {
    if let Command::Laser { on } = cmd {
        (state.laser_sink)(*on);
        return;
    }
    if let Ok(mut ex) = state.executor.lock() {
        let _ = ex.execute(cmd);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::executor::Executor;
    use std::sync::{Arc, Mutex as StdMutex};

    fn test_state() -> Arc<HostState> {
        // HostState::new membaca config asli — aman untuk test (hanya baca).
        Arc::new(HostState::new(
            Arc::new(|_| {}),
            Arc::new(|_| {}),
        ))
    }

    fn pipe_pair() -> (Pipe, mpsc::Sender<SessionEvent>, mpsc::Receiver<String>) {
        let (inp_tx, inp_rx) = mpsc::channel(64);
        let (out_tx, out_rx) = mpsc::channel(64);
        (Pipe { out: out_tx, inp: inp_rx }, inp_tx, out_rx)
    }

    #[tokio::test]
    async fn auth_token_thenready_and_noop_cmd() {
        let state = test_state();
        let token = state.token();
        let (pipe, inp, mut out) = pipe_pair();
        let h = tokio::spawn(handle_pipe(pipe, state.clone()));
        inp.send(SessionEvent::Text(ClientMsg::Auth { token, device: "uji".into() }.encode())).await.unwrap();
        let ready = tokio::time::timeout(Duration::from_secs(2), out.recv()).await.unwrap().unwrap();
        assert!(ready.contains("\"ready\""), "{ready}");
        // Perintah tidak berbahaya: gerakan 0 & laser off.
        inp.send(SessionEvent::Text(ClientMsg::Cmd(Command::Move { dx: 0, dy: 0 }).encode())).await.unwrap();
        inp.send(SessionEvent::Text(ClientMsg::Cmd(Command::Laser { on: false }).encode())).await.unwrap();
        inp.send(SessionEvent::Text(ClientMsg::Ping.encode())).await.unwrap();
        let pong = tokio::time::timeout(Duration::from_secs(2), out.recv()).await.unwrap().unwrap();
        assert!(pong.contains("pong"), "{pong}");
        inp.send(SessionEvent::Closed).await.unwrap();
        h.abort();
    }

    #[tokio::test]
    async fn pin_flow_issues_device_token() {
        let state = test_state();
        let (pipe, inp, mut out) = pipe_pair();
        let h = tokio::spawn(handle_pipe(pipe, state.clone()));
        inp.send(SessionEvent::Text(ClientMsg::PinStart { device: "hp-uji".into() }.encode())).await.unwrap();
        let wait = tokio::time::timeout(Duration::from_secs(2), out.recv()).await.unwrap().unwrap();
        let pin = match HostMsg::decode(&wait) { Some(HostMsg::PinWait { pin }) => pin, other => panic!("{other:?}") };
        assert_eq!(pin.len(), 6);
        inp.send(SessionEvent::Text(ClientMsg::PinOk { pin: "000000".into() }.encode())).await.unwrap();
        let err = tokio::time::timeout(Duration::from_secs(2), out.recv()).await.unwrap().unwrap();
        assert!(err.contains("\"err\""), "{err}");
        // PIN yang benar pada sesi baru (PIN lama terhapus saat denied).
        inp.send(SessionEvent::Text(ClientMsg::PinStart { device: "hp-uji".into() }.encode())).await.unwrap();
        let wait2 = tokio::time::timeout(Duration::from_secs(2), out.recv()).await.unwrap().unwrap();
        let pin2 = match HostMsg::decode(&wait2) { Some(HostMsg::PinWait { pin }) => pin, other => panic!("{other:?}") };
        inp.send(SessionEvent::Text(ClientMsg::PinOk { pin: pin2 }.encode())).await.unwrap();
        let ready = tokio::time::timeout(Duration::from_secs(2), out.recv()).await.unwrap().unwrap();
        match HostMsg::decode(&ready) {
            Some(HostMsg::Ready { token: Some(t), .. }) => assert!(state.valid_token(&t)),
            other => panic!("{other:?}"),
        }
        h.abort();
        let _ = Executor::new();
        let _keep = StdMutex::new(());
    }
}
