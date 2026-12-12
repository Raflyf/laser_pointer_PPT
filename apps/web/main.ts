/* PointerPPT — satu frontend untuk panel host (Tauri desktop), remote browser (LAN), dan remote Android (Tauri mobile).
   Mode ditentukan otomatis: desktop Tauri = host; selain itu = remote. ?mode=host|remote boleh memaksa (testing). */
/* PointerPPT — frontend TypeScript: panel host (Tauri desktop), remote browser (LAN), remote Android (Tauri mobile). */

// ---------- tipe domain (kontrak dengan pointer-core) ----------
interface PointerSettings { speed: number; gyro: number; vibrate: boolean }
type Target =
  | { kind: "lan"; host: string; port: number; secure: boolean; token: string | null }
  | { kind: "relay"; wss: string; code: string; token: string | null };
type LastTarget = Target & { name?: string };
interface ModeLink { label: string; url: string; payload: string; qr_svg: string }
interface PairingInfo {
  name: string; lan: ModeLink | null; tailscale: ModeLink | null; relay: ModeLink;
  relay_configured: boolean; relay_url: string; code: string;
  pin: { pin: string; device: string } | null; ppt: boolean; clients: number; https: boolean;
}
interface TauriGlobal {
  core: { invoke(cmd: string, args?: Record<string, unknown>): Promise<any> };
  event?: { listen(name: string, cb: (e: { payload: unknown }) => void): Promise<unknown> };
}
function tauri(): TauriGlobal | undefined {
  return (window as unknown as { __TAURI__?: TauriGlobal }).__TAURI__;
}

const $ = <T extends HTMLElement = HTMLElement>(sel: string): T =>
  document.querySelector(sel) as T;
const clamp = (v: number, lo: number, hi: number): number => Math.max(lo, Math.min(hi, v));

/* ---------------- util umum ---------------- */
const toastEl = $("#toast");
let toastTimer: ReturnType<typeof setTimeout> | null = null;
function toast(msg: string, ms = 2400): void {
  toastEl.textContent = msg;
  toastEl.hidden = false;
  if (toastTimer) clearTimeout(toastTimer);
  toastTimer = setTimeout(() => (toastEl.hidden = true), ms);
}

const Store = {
  get<T>(k: string, d: T): T { try { const v = localStorage.getItem(k); return v ? (JSON.parse(v) as T) : d; } catch { return d; } },
  set(k: string, v: unknown): void { try { localStorage.setItem(k, JSON.stringify(v)); } catch {} },
};
const settings: PointerSettings = Object.assign({ speed: 1.2, gyro: 1.4, vibrate: true }, Store.get<Partial<PointerSettings>>("pointerppt.settings", {}));
function saveSettings(): void { Store.set("pointerppt.settings", settings); }
function buzz(ms = 8): void { if (settings.vibrate && navigator.vibrate) { try { navigator.vibrate(ms); } catch {} } }

function isTauri(): boolean { const t = tauri(); return !!(t && t.core && t.core.invoke); }
function invoke(cmd: string, args?: Record<string, unknown>): Promise<any> {
  if (!isTauri()) return Promise.reject(new Error("Tauri tidak tersedia"));
  return tauri()!.core.invoke(cmd, args || {});
}
function deviceName(): string {
  const ua = navigator.userAgent;
  if (/Android/i.test(ua)) return "HP Android";
  if (/iPhone|iPad|iPod/i.test(ua)) return "iPhone / iPad";
  if (/Windows/i.test(ua)) return "Laptop Windows";
  if (/Macintosh/i.test(ua)) return "Mac";
  return "Browser";
}
const isAndroidTauri = (): boolean => isTauri() && /Android/i.test(navigator.userAgent);

/* ---------------- mode & layar ---------------- */
function detectMode(): "host" | "remote" {
  const q = new URLSearchParams(location.search).get("mode");
  if (q === "host" || q === "remote") return q;
  if (isTauri()) return /Android|iPhone|iPad/i.test(navigator.userAgent) ? "remote" : "host";
  return "remote"; // browser dari server LAN mana pun
}
const MODE = detectMode();
function showScreen(id: string): void {
  for (const s of ["screen-host", "screen-connect", "screen-pin", "screen-pad"]) {
    document.getElementById(s)!.hidden = s !== id;
  }
}

/* ============================================================
   HOST UI (desktop)
   ============================================================ */
function initHost(): void {
  showScreen("screen-host");
  let mode: "lan" | "ts" | "relay" = "lan";
  let lastQr = "";
  let current: PairingInfo | null = null;
  let httpsOn = true;

  const tabEls: Record<"lan" | "ts" | "relay", HTMLButtonElement> = { lan: $<HTMLButtonElement>("#tab-lan"), ts: $<HTMLButtonElement>("#tab-ts"), relay: $<HTMLButtonElement>("#tab-relay") };
  function setMode(m: "lan" | "ts" | "relay"): void {
    mode = m;
    for (const [k, el] of Object.entries(tabEls)) {
      el.classList.toggle("active", k === m);
      el.setAttribute("aria-selected", String(k === m));
    }
    lastQr = "";
    render(true);
  }
  tabEls.lan.onclick = () => setMode("lan");
  tabEls.ts.onclick = () => setMode("ts");
  tabEls.relay.onclick = () => setMode("relay");

  function render(force: boolean): void {
    if (!current) return;
    const info = current;
    $("#host-devname").textContent = `Panel host · ${info.name}`;
    tabEls.lan.disabled = !info.lan;
    tabEls.ts.disabled = !info.tailscale;
    if (mode === "lan" && !info.lan) mode = info.tailscale ? "ts" : "relay";
    if (mode === "ts" && !info.tailscale) mode = "lan";

    const link = mode === "lan" ? info.lan : mode === "ts" ? info.tailscale : info.relay;
    const box = $("#qr-box");
    const relayUnset = mode === "relay" && !info.relay_configured;
    if (relayUnset) {
      box.innerHTML = `<p style="color:#8a8172;font-weight:700;text-align:center;margin:0">Atur alamat relay<br>di bawah ini,<br>lalu QR muncul.</p>`;
      $("#qr-url").textContent = "";
      $("#qr-caption").textContent = "Mode internet butuh relay — server kecil penerus pesan.";
    } else if (link) {
      if (link.qr_svg !== lastQr || force) {
        box.innerHTML = link.qr_svg;
        lastQr = link.qr_svg;
      }
      $("#qr-url").textContent = link.url || link.payload;
      $("#qr-caption").textContent =
        mode === "lan"
          ? info.https
            ? "Pindai dari kamera HP. Peringatan sertifikat di browser itu normal — pilih Lanjutkan."
            : "Pindai dari kamera HP — langsung terhubung, tanpa peringatan."
          : mode === "ts"
            ? "Pindai dari HP yang masuk Tailscale yang sama — jalan dari jaringan mana pun."
            : "Pindai dari aplikasi PointerPPT di HP. Berfungsi di jaringan apa pun.";
    }
    $("#relay-extra").hidden = mode !== "relay";
    if (mode === "relay") {
      $("#relay-code").textContent = info.code;
      const input = $<HTMLInputElement>("#relay-url-input");
      if (document.activeElement !== input && input.value !== (info.relay_url || "")) {
        input.value = info.relay_url || "";
      }
    }
    const note =
      mode === "lan" && info.https
        ? "QR Wi-Fi memakai HTTPS agar sensor miring (gyro) berfungsi di browser HP. Aplikasi Android tidak butuh langkah ini."
        : mode === "ts"
          ? "Tailscale terdeteksi di laptop ini. HP harus masuk tailnet yang sama (gratis, sekali pasang)."
          : "";
    $("#host-mode-note").textContent = note;

    // Status
    const ppt = $("#st-ppt");
    ppt.className = "pill " + (info.ppt ? "pill-on" : "pill-off");
    ppt.innerHTML = `<span class="dot"></span>${info.ppt ? "Terdeteksi berjalan" : "Tidak terdeteksi"}`;
    $("#st-clients").textContent = String(info.clients);
    httpsOn = !!info.https;
    const sw = $("#btn-https");
    sw.setAttribute("aria-checked", String(httpsOn));

    // Pin
    const pinCard = $("#pin-card");
    if (info.pin) {
      pinCard.hidden = false;
      $("#pin-device").textContent = info.pin.device || "HP";
      $("#pin-big").textContent = info.pin.pin.replace(/^(\d{3})(\d{3})$/, "$1 $2");
    } else {
      pinCard.hidden = true;
    }
  }

  async function refresh(): Promise<void> {
    if (document.hidden) return; // panel di tray: jangan bangunkan CPU untuk polling
    try {
      current = await invoke("pairing_info");
      render(false);
    } catch (e) {
      /* panel host dibuka di luar Tauri (testing browser): abaikan */
    }
  }

  $("#btn-copy-link").onclick = async () => {
    if (!current) return;
    const link = mode === "lan" ? current.lan : mode === "ts" ? current.tailscale : current.relay;
    const text = link ? (mode === "relay" ? link.payload : link.url) : "";
    if (!text) { toast("Belum ada tautan untuk mode ini"); return; }
    try {
      await navigator.clipboard.writeText(text);
      toast("Tersalin — tempel di mana saja");
    } catch {
      const ta = document.createElement("textarea");
      ta.value = text; document.body.appendChild(ta); ta.select();
      document.execCommand("copy"); ta.remove();
      toast("Tersalin");
    }
    buzz();
  };

  $("#btn-relay-save").onclick = async () => {
    const url = $<HTMLInputElement>("#relay-url-input").value.trim();
    try {
      await invoke("set_relay_url", { url });
      toast(url ? "Relay disimpan — host menyambung…" : "Relay dimatikan. Mode Wi-Fi tetap jalan.");
      refresh();
    } catch { toast("Gagal menyimpan relay"); }
    buzz();
  };

  function twoStep(btn: HTMLButtonElement, label: string, action: () => Promise<void>): void {
    let armed = false;
    let timer: ReturnType<typeof setTimeout> | null = null;
    const originalLabel = btn.textContent ?? "";
    btn.onclick = async () => {
      if (!armed) {
        armed = true;
        btn.textContent = label;
        timer = setTimeout(() => { armed = false; btn.textContent = originalLabel; }, 3000);
        return;
      }
      clearTimeout(timer ?? undefined); armed = false; btn.textContent = originalLabel;
      await action();
    };
  }
  twoStep($<HTMLButtonElement>("#btn-token-baru"), "Yakin? HP lama terputus", async () => {
    await invoke("rotate_token");
    toast("Token baru dibuat — QR diperbarui");
    refresh();
  });
  twoStep($<HTMLButtonElement>("#btn-code-baru"), "Yakin ganti kode?", async () => {
    await invoke("rotate_relay_code");
    toast("Kode ruang relay baru");
    refresh();
  });

  $("#btn-https").onclick = async () => {
    httpsOn = !httpsOn;
    $("#btn-https").setAttribute("aria-checked", String(httpsOn));
    try { await invoke("set_https", { enabled: httpsOn }); } catch {}
    toast(httpsOn ? "HTTPS dinyalakan (berlaku setelah aplikasi dibuka ulang)" : "HTTPS dimatikan (berlaku setelah dibuka ulang)");
    buzz();
  };
  $("#btn-pin-tolak").onclick = async () => {
    try { await invoke("deny_pin"); } catch {}
    toast("PIN ditolak");
    setTimeout(refresh, 200);
  };

  // Event Tauri mempercepat refresh; polling 1.5 dtk adalah jaring pengaman.
  const t = tauri();
  if (isTauri() && t && t.event?.listen) {
    for (const ev of ["host://pin-pending", "host://pin-cleared", "host://clients"]) {
      t.event.listen(ev, () => { void refresh(); }).catch(() => {});
    }
  }
  refresh();
  setInterval(refresh, 1500);
}

/* ============================================================
   REMOTE — koneksi
   ============================================================ */
interface RemoteState {
  ws: WebSocket | null;
  target: Target | null;
  ready: boolean;
  manualClose: boolean;
  backoff: number;
  pingTimer: ReturnType<typeof setInterval> | null;
  pin: string | null;
  pinTimer: ReturnType<typeof setInterval> | null;
  laserOn: boolean;
  lastInfoName: string;
  _retrying: boolean;
}
const R: RemoteState = {
  ws: null, target: null, ready: false, manualClose: false, backoff: 1000,
  pingTimer: null, pin: null, pinTimer: null, laserOn: false, lastInfoName: "", _retrying: false,
};

function wsUrlFor(t: Target): string | null {
  if (t.kind === "relay") {
    let b = (t.wss || "").trim().replace(/\/+$/, "");
    if (!b) return null;
    if (!b.includes("://")) b = "https://" + b;
    b = b.replace(/^https:\/\//, "wss://").replace(/^http:\/\//, "ws://");
    if (!b.endsWith("/ws")) b += "/ws";
    return `${b}?code=${encodeURIComponent(t.code)}&role=remote`;
  }
  return `${t.secure ? "wss" : "ws"}://${t.host}:${t.port}/ws`;
}

function parseQrPayload(raw: unknown): Target | null {
  const s = String(raw || "").trim();
  try {
    if (s.startsWith("pointerppt://relay")) {
      const u = new URL(s);
      const wss = u.searchParams.get("u");
      const code = u.searchParams.get("code");
      const k = u.searchParams.get("k");
      if (wss && code && k) return { kind: "relay", wss, code, token: k };
      return null;
    }
    if (/^https?:\/\//i.test(s)) {
      const u = new URL(s);
      const k = u.searchParams.get("k");
      if (!k) return null;
      return {
        kind: "lan",
        host: u.hostname,
        port: Number(u.port || (u.protocol === "https:" ? 8788 : 8787)),
        secure: u.protocol === "https:",
        token: k,
      };
    }
  } catch {}
  return null;
}

function send(obj: unknown): void {
  if (R.ws && R.ws.readyState === WebSocket.OPEN) R.ws.send(JSON.stringify(obj));
}
function sendCmd(c: Record<string, unknown>): void {
  if (!R.ready) return;
  send({ t: "cmd", ...c });
}

function setPadStatus(text: string, on: boolean): void {
  const pill = $("#pad-status");
  pill.className = "pill " + (on ? "pill-on" : "pill-off");
  $("#pad-status-text").textContent = text;
}
function setPptPill(active: boolean): void {
  const el = $("#pad-ppt");
  el.hidden = !active;
  el.className = "pill " + (active ? "pill-on" : "pill-off");
}

function saveLast(token?: string | null): void {
  if (!R.target) return;
  Store.set("pointerppt.last", { ...R.target, token: token || R.target.token || null, name: R.lastInfoName });
}
function loadLast(): LastTarget | null { return Store.get<LastTarget | null>("pointerppt.last", null); }

function describeTarget(t: Target | null | undefined): string {
  if (!t) return "";
  return t.kind === "relay" ? `relay ${t.wss} · kode ${t.code}` : `${t.host}:${t.port}`;
}

function connect(target: Target): void {
  closeWs(true);
  R.target = target;
  R.ready = false;
  R.manualClose = false;
  const url = wsUrlFor(target);
  if (!url) { connectError("Alamat tujuan tidak lengkap."); return; }
  showScreen("screen-pad");
  setPadStatus("Menyambung…", false);
  setPptPill(false);
  $("#pad-hostname").textContent = "ke " + describeTarget(target);
  $("#set-target").textContent = describeTarget(target);
  let ws;
  try { ws = new WebSocket(url); } catch { scheduleReconnect(); return; }
  R.ws = ws;

  ws.onopen = () => {
    R.backoff = 1000;
    if (target.token) {
      send({ t: "auth", token: target.token, device: deviceName() });
    } else {
      send({ t: "pin_start", device: deviceName() });
    }
    clearInterval(R.pingTimer ?? undefined);
    R.pingTimer = setInterval(() => send({ t: "ping" }), 20000);
  };
  ws.onmessage = (ev) => {
    let m; try { m = JSON.parse(ev.data); } catch { return; }
    if (m.t === "ready") {
      R.ready = true;
      R.lastInfoName = m.name || "";
      if (m.token) target.token = m.token;
      saveLast(m.token);
      setPadStatus("Terhubung", true);
      setPptPill(!!m.ppt);
      $("#pad-hostname").textContent = m.name ? `ke ${m.name}` : "ke " + describeTarget(target);
      showScreen("screen-pad");
      buzz(14);
    } else if (m.t === "pin_wait") {
      R.pin = m.pin;
      showPinScreen(m.pin);
    } else if (m.t === "ppt") {
      setPptPill(!!m.active);
    } else if (m.t === "laser") {
      setLaser(!!m.on);
    } else if (m.t === "err") {
      stopPinCountdown();
      R.pin = null;
      if (!R.ready) showScreen("screen-connect");
      connectError(m.msg || "Ditolak host.");
    }
  };
  ws.onclose = () => {
    clearInterval(R.pingTimer ?? undefined);
    const wasReady = R.ready;
    R.ready = false;
    stopGyroLoop();
    if (R.manualClose) return;
    if (R.pin) { stopPinCountdown(); R.pin = null; }
    if (wasReady) {
      setPadStatus("Terputus — menyambung ulang…", false);
      toast("Sambungan putus. Mencoba menyambung ulang…");
      scheduleReconnect();
    } else if (target.token || target.kind === "relay" || R.target) {
      // Gagal sebelum ready: bila ini percobaan ulang terjadwal, biarkan; selain itu laporkan.
      if (!R._retrying) {
        showScreen("screen-connect");
        connectError("Tidak bisa terhubung ke host. Periksa jaringan & coba lagi.");
      } else {
        scheduleReconnect();
      }
    }
  };
  ws.onerror = () => { try { ws.close(); } catch {} };
}

let reconnectTimer: ReturnType<typeof setTimeout> | null = null;
function scheduleReconnect(): void {
  clearTimeout(reconnectTimer ?? undefined);
  if (!R.target || R.manualClose) return;
  R._retrying = true;
  reconnectTimer = setTimeout(() => {
    R._retrying = false;
    if (R.target) connect(R.target);
  }, R.backoff);
  R.backoff = Math.min(6000, R.backoff * 2);
}

function closeWs(silent?: boolean): void {
  clearInterval(R.pingTimer ?? undefined);
  clearTimeout(reconnectTimer ?? undefined);
  if (R.ws) { try { R.ws.onclose = null; R.ws.close(); } catch {} R.ws = null; }
  R.ready = false;
  if (silent) R.manualClose = true;
}

function connectError(msg: string): void {
  const el = $("#connect-err");
  el.textContent = msg;
  el.hidden = false;
}

/* ---------------- PIN screen ---------------- */
function showPinScreen(pin: string): void {
  showScreen("screen-pin");
  $("#pin-remote-big").textContent = pin.replace(/^(\d{3})(\d{3})$/, "$1 $2");
  let left = 120;
  const label = $("#pin-countdown");
  const tick = () => {
    label.textContent = `${Math.floor(left / 60)}:${String(left % 60).padStart(2, "0")}`;
    if (left <= 0) {
      stopPinCountdown();
      closeWs(false); R.manualClose = true;
      showScreen("screen-connect");
      connectError("Waktu PIN habis. Coba sambungkan lagi.");
      clearInterval(pinTick);
    }
    left--;
  };
  const pinTick = setInterval(tick, 1000);
  R.pinTimer = pinTick;
  tick();
  buzz(12);
}
function stopPinCountdown(): void {
  if (R.pinTimer) clearInterval(R.pinTimer);
  R.pinTimer = null;
}
$("#btn-pin-ok").onclick = () => {
  if (!R.pin) return;
  send({ t: "pin_ok", pin: R.pin });
  $("#btn-pin-ok").textContent = "Memasangkan…";
  setTimeout(() => { $("#btn-pin-ok").textContent = "Angka sama — Pasangkan"; }, 2500);
  buzz();
};
$("#btn-pin-cancel").onclick = () => {
  stopPinCountdown();
  R.pin = null;
  R.manualClose = true;
  closeWs(true);
  showScreen("screen-connect");
  buzz();
};

/* ============================================================
   REMOTE — touchpad
   ============================================================ */
interface TouchState {
  pointers: Map<number, { x: number; y: number }>;
  startX: number; startY: number; startT: number; lastX: number; lastY: number;
  moved: number; dragging: boolean;
  longTimer: ReturnType<typeof setTimeout> | null;
  tapTimer: ReturnType<typeof setTimeout> | null;
  lastTap: { t: number; x: number; y: number };
  accDx: number; accDy: number; raf: number;
  scrolling: boolean; scrollAcc: number; prevCenterY: number | null;
  lastScrollT: number; velocity: number; momentumRaf: number;
}
const touch: TouchState = {
  pointers: new Map(),
  startX: 0, startY: 0, startT: 0,
  lastX: 0, lastY: 0,
  moved: 0,
  dragging: false,
  longTimer: null,
  tapTimer: null,
  lastTap: { t: 0, x: 0, y: 0 },
  accDx: 0, accDy: 0,
  raf: 0,
  // scroll dua jari
  scrolling: false,
  scrollAcc: 0,
  prevCenterY: null,
  lastScrollT: 0,
  velocity: 0,
  momentumRaf: 0,
};

function flushMove(): void {
  touch.raf = 0;
  if (Math.abs(touch.accDx) < 0.5 && Math.abs(touch.accDy) < 0.5) return;
  sendCmd({ k: "move", dx: Math.round(touch.accDx), dy: Math.round(touch.accDy) });
  touch.accDx = 0; touch.accDy = 0;
}
function queueMove(dx: number, dy: number): void {
  touch.accDx += dx; touch.accDy += dy;
  if (!touch.raf) touch.raf = requestAnimationFrame(flushMove);
}

function initPad(): void {
  const zone = $("#touch-zone");
  const cursor = $("#touch-cursor");
  const hint = $("#touch-hint");

  function showDot(x: number, y: number): void {
    const r = zone.getBoundingClientRect();
    cursor.style.left = clamp(x - r.left, 10, r.width - 10) + "px";
    cursor.style.top = clamp(y - r.top, 10, r.height - 10) + "px";
    cursor.classList.add("show");
  }
  function hideDot() { cursor.classList.remove("show"); }
  function centerOf() {
    const pts = [...touch.pointers.values()];
    return { x: pts.reduce((a, p) => a + p.x, 0) / pts.length, y: pts.reduce((a, p) => a + p.y, 0) / pts.length };
  }

  zone.addEventListener("contextmenu", (e) => e.preventDefault());

  zone.addEventListener("pointerdown", (e) => {
    zone.setPointerCapture?.(e.pointerId);
    touch.pointers.set(e.pointerId, { x: e.clientX, y: e.clientY });
    showDot(e.clientX, e.clientY);
    cancelAnimationFrame(touch.momentumRaf);
    if (touch.pointers.size === 1) {
      touch.startX = touch.lastX = e.clientX;
      touch.startY = touch.lastY = e.clientY;
      touch.startT = performance.now();
      touch.moved = 0;
      touch.dragging = false;
      clearTimeout(touch.tapTimer ?? undefined);
      touch.longTimer = setTimeout(() => {
        if (touch.pointers.size === 1 && touch.moved < 14 && !touch.dragging) {
          touch.dragging = true;
          sendCmd({ k: "down", btn: "left" });
          buzz(25);
          toast("MODE SERET — lepas untuk melepas");
        }
      }, 460);
    } else if (touch.pointers.size === 2) {
      clearTimeout(touch.longTimer ?? undefined);
      touch.scrolling = true;
      touch.scrollAcc = 0;
      const c = centerOf();
      touch.prevCenterY = c.y;
      touch.velocity = 0;
      touch.lastScrollT = performance.now();
    }
    e.preventDefault();
  });

  zone.addEventListener("pointermove", (e) => {
    if (!touch.pointers.has(e.pointerId)) return;
    const prev = touch.pointers.get(e.pointerId);
    if (!prev) return;
    touch.pointers.set(e.pointerId, { x: e.clientX, y: e.clientY });
    showDot(e.clientX, e.clientY);
    const dx = e.clientX - prev.x, dy = e.clientY - prev.y;

    if (touch.pointers.size === 2 && touch.scrolling) {
      const c = centerOf();
      const dCenter = c.y - (touch.prevCenterY ?? c.y);
      touch.prevCenterY = c.y;
      const now = performance.now();
      const dt = Math.max(1, now - touch.lastScrollT);
      touch.velocity = (dCenter / dt) * 16.7; // px per frame ~60fps
      touch.lastScrollT = now;
      touch.scrollAcc += dCenter;
      const units = Math.trunc(touch.scrollAcc / 34);
      if (units !== 0) {
        touch.scrollAcc -= units * 34;
        sendCmd({ k: "scroll", dy: clamp(units, -20, 20) });
      }
      return;
    }
    if (touch.pointers.size !== 1) return;
    touch.moved += Math.hypot(dx, dy);
    const dist = Math.hypot(dx, dy);
    const accel = touch.dragging ? 1 : clamp(1 + dist * 0.05, 1, 2.3);
    queueMove(dx * settings.speed * accel, dy * settings.speed * accel);
  });

  function endPointer(e: PointerEvent): void {
    const was = touch.pointers.delete(e.pointerId);
    if (!was) return;
    clearTimeout(touch.longTimer ?? undefined);
    if (touch.pointers.size > 0) {
      const rest = [...touch.pointers.values()];
      if (rest[0]) showDot(rest[0].x, rest[0].y);
      if (touch.pointers.size === 1) {
        const p = [...touch.pointers.values()][0];
        touch.lastX = p.x; touch.lastY = p.y;
        touch.prevCenterY = null;
      }
      return;
    }
    hideDot();
    const wasScroll = touch.scrolling;
    touch.scrolling = false;
    if (touch.dragging) {
      touch.dragging = false;
      sendCmd({ k: "up", btn: "left" });
      buzz();
      return;
    }
    if (wasScroll) {
      startMomentum();
      return;
    }
    const dur = performance.now() - touch.startT;
    if (dur < 300 && touch.moved < 12) {
      const now = performance.now();
      const isDouble = now - touch.lastTap.t < 380 && Math.hypot(e.clientX - touch.lastTap.x, e.clientY - touch.lastTap.y) < 34;
      if (isDouble) {
        clearTimeout(touch.tapTimer ?? undefined);
        touch.lastTap.t = 0;
        sendCmd({ k: "click", btn: "right" });
        buzz(12);
      } else {
        touch.lastTap = { t: now, x: e.clientX, y: e.clientY };
        touch.tapTimer = setTimeout(() => {
          sendCmd({ k: "click", btn: "left" });
          buzz(8);
        }, 230);
      }
    }
  }
  zone.addEventListener("pointerup", endPointer);
  zone.addEventListener("pointercancel", endPointer);

  function startMomentum(): void {
    let v = touch.velocity;
    if (Math.abs(v) < 1.2) return;
    hint.classList.remove("gone");
    const step = () => {
      v *= 0.92;
      touch.scrollAcc += v;
      const units = Math.trunc(touch.scrollAcc / 34);
      if (units !== 0) {
        touch.scrollAcc -= units * 34;
        sendCmd({ k: "scroll", dy: clamp(units, -20, 20) });
      }
      if (Math.abs(v) >= 0.7) touch.momentumRaf = requestAnimationFrame(step);
    };
    touch.momentumRaf = requestAnimationFrame(step);
  }

  // Tombol klik sudut: hentikan rambatan agar tidak dianggap sentuhan pad.
  for (const [id, btn] of [["btn-click-left", "left"], ["btn-click-right", "right"]]) {
    const el = document.getElementById(id)!;
    el.addEventListener("pointerdown", (e) => {
      e.stopPropagation(); e.preventDefault();
      sendCmd({ k: "click", btn });
      buzz(10);
    });
  }
  zone.addEventListener("pointerdown", () => hint.classList.add("gone"), { once: true });
}

/* ============================================================
   REMOTE — gyro
   ============================================================ */
interface GyroState {
  active: boolean; centerBeta: number | null; centerGamma: number | null;
  beta: number | null; gamma: number | null; emaB: number; emaG: number;
  timer: ReturnType<typeof setInterval> | null; heard: boolean;
}
const gyro: GyroState = {
  active: false, centerBeta: null, centerGamma: null, beta: null, gamma: null,
  emaB: 0, emaG: 0, timer: null, heard: false,
};
/* Listener sensor hanya terdaftar saat mode gyro aktif — di luar itu OS tidak
   mengantarkan event miring sama sekali (hemat CPU/baterai di HP). */
function onOrientation(e: DeviceOrientationEvent): void {
  if (e.beta === null || e.gamma === null) return;
  if (!gyro.heard) { gyro.heard = true; }
  gyro.beta = e.beta; gyro.gamma = e.gamma;
}

function gyroStep(): void {
  const bNow = gyro.beta, gNow = gyro.gamma;
  if (bNow === null || gNow === null || !R.ready) return;
  if (gyro.centerBeta === null || gyro.centerGamma === null) { gyro.centerBeta = bNow; gyro.centerGamma = gNow; }
  gyro.emaB = gyro.emaB * 0.75 + bNow * 0.25;
  gyro.emaG = gyro.emaG * 0.75 + gNow * 0.25;
  const dB = gyro.emaB - gyro.centerBeta;
  const dG = gyro.emaG - gyro.centerGamma;
  const dz = 1.1;
  const axis = (v: number): number => (Math.abs(v) < dz ? 0 : v - Math.sign(v) * dz);
  const dx = clamp(axis(dG) * settings.gyro * 1.5, -46, 46);
  const dy = clamp(axis(dB) * settings.gyro * 1.5, -46, 46);
  if (dx || dy) sendCmd({ k: "move", dx: Math.round(dx), dy: Math.round(dy) });
  const dot = $("#gyro-dot");
  const cx = clamp(dG * 3.2, -78, 78), cy = clamp(dB * 3.2, -78, 78);
  dot.style.transform = `translate(${cx}px, ${cy}px)`;
}
function startGyroLoop(): void {
  stopGyroLoop();
  window.addEventListener("deviceorientation", onOrientation);
  gyro.emaB = gyro.beta ?? 0; gyro.emaG = gyro.gamma ?? 0;
  gyro.timer = setInterval(gyroStep, 33);
}
function stopGyroLoop(): void {
  window.removeEventListener("deviceorientation", onOrientation);
  if (gyro.timer) clearInterval(gyro.timer);
  gyro.timer = null;
}
async function enableGyroMode(): Promise<void> {
  const hint = $("#gyro-hint");
  const DOE = DeviceOrientationEvent as unknown as { requestPermission?: () => Promise<string> };
  if (typeof DOE !== "undefined" && typeof DOE.requestPermission === "function") {
    try { await DOE.requestPermission(); } catch {}
  }
  if (!("DeviceOrientationEvent" in window)) {
    hint.textContent = "Browser ini tidak memberi akses sensor miring. Pakai aplikasi Android PointerPPT, atau buka halaman lewat mode HTTPS (port 8788) di panel host.";
    return;
  }
  gyro.heard = false;
  setTimeout(() => {
    if (gyro.active && !gyro.heard) {
      hint.textContent = "Sensor belum memberi data. Di browser biasa, gyro hanya berfungsi lewat HTTPS (port 8788) — atau pakai aplikasi Android.";
    }
  }, 1600);
  hint.textContent = "Arahkan HP ke layar, lalu miringkan pelan. Ketuk “Tengah di sini” untuk mengkalibrasi ulang.";
  startGyroLoop();
}
$("#btn-gyro-center").onclick = () => {
  gyro.centerBeta = gyro.beta; gyro.centerGamma = gyro.gamma;
  gyro.emaB = gyro.beta ?? 0; gyro.emaG = gyro.gamma ?? 0;
  buzz(14);
  toast("Titik tengah disimpan");
};

/* ============================================================
   REMOTE — tombol & mode
   ============================================================ */
function setLaser(on: boolean): void {
  R.laserOn = on;
  const b = $("#btn-laser-global");
  b.setAttribute("aria-pressed", String(on));
  b.querySelector("span")!.textContent = on ? "Laser: ON" : "Laser layar";
}
function pressKey(key: string): void {
  sendCmd({ k: "key", key });
  buzz(10);
}
function initPadButtons(): void {
  $("#btn-prev").onclick = () => pressKey("prev");
  $("#btn-next").onclick = () => pressKey("next");
  $("#btn-f5").onclick = () => pressKey("f5");
  $("#btn-esc").onclick = () => pressKey("esc");
  $("#btn-black").onclick = () => pressKey("black");
  $("#btn-laser-ppt").onclick = () => pressKey("laser_ppt");
  $("#btn-laser-global").onclick = () => {
    const next = !R.laserOn;
    setLaser(next);
    sendCmd({ k: "laser", on: next });
    buzz(next ? 20 : 8);
    toast(next ? "Laser layar mengikuti kursor laptop" : "Laser layar mati");
  };

  const setModeBtn = (gyroMode: boolean): void => {
    $("#mode-touch").classList.toggle("active", !gyroMode);
    $("#mode-touch").setAttribute("aria-selected", String(!gyroMode));
    $("#mode-gyro").classList.toggle("active", gyroMode);
    $("#mode-gyro").setAttribute("aria-selected", String(gyroMode));
    $("#touch-zone").hidden = gyroMode;
    $("#gyro-zone").hidden = !gyroMode;
    gyro.active = gyroMode;
    if (gyroMode) enableGyroMode(); else stopGyroLoop();
    buzz();
  };
  $("#mode-touch").onclick = () => setModeBtn(false);
  $("#mode-gyro").onclick = () => setModeBtn(true);
}

/* ============================================================
   REMOTE — layar sambung
   ============================================================ */
async function scanQr(): Promise<void> {
  // Plugin barcode-scanner: invoke('plugin:barcode-scanner|scan', {...options})
  // dengan options { formats: ["QR_CODE"] } — sama persis binding JS resminya.
  try {
    let text = null;
    if (isTauri()) {
      try { await invoke("plugin:barcode-scanner|request_permissions"); } catch {}
      const res = await invoke("plugin:barcode-scanner|scan", { formats: ["QR_CODE"] });
      text = typeof res === "string" ? res : res?.content || res?.text;
    }
    if (!text) { toast("Pemindaian dibatalkan"); return; }
    const target = parseQrPayload(text);
    if (!target) { toast("QR tidak dikenali PointerPPT"); return; }
    toast("QR terbaca — menyambung…");
    connect(target);
  } catch (e) {
    toast("Pemindai tidak tersedia di perangkat ini — pakai isian manual / PIN.");
  }
}

async function discover(): Promise<void> {
  const list = $("#discover-list");
  list.innerHTML = `<p class="fine-note">Mencari di Wi-Fi… pastikan laptop menjalankan PointerPPT.</p>`;
  try {
    const hosts = await invoke("discover_hosts");
    if (!hosts || !hosts.length) {
      list.innerHTML = `<p class="fine-note">Tidak ada host ditemukan. Laptop &amp; HP harus di Wi-Fi yang sama (bukan Wi-Fi tamu terisolasi). Atau pindai QR.</p>`;
      return;
    }
    list.innerHTML = "";
    for (const h of hosts) {
      const b = document.createElement("button");
      b.type = "button";
      b.className = "discovered";
      b.innerHTML = `<svg class="ic"><use href="#i-wifi"/></svg><span>${escapeHtml(h.name || "PointerPPT")}<br><span class="mono">${escapeHtml(h.host)}:${h.port}</span></span>`;
      b.onclick = () => connect({ kind: "lan", host: h.host, port: h.port || 8787, secure: false, token: null });
      list.appendChild(b);
    }
    buzz();
  } catch {
    list.innerHTML = `<p class="fine-note">Pencarian tidak tersedia di sini. Pakai QR atau ketik alamat IP manual.</p>`;
  }
}
function escapeHtml(s: string): string {
  return String(s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c] ?? c));
}

function initConnectScreen(): void {
  // Tampilkan cara yang relevan dengan konteks.
  const tauriMobile = isAndroidTauri();
  $("#btn-scan").hidden = !tauriMobile;
  $("#btn-discover").hidden = !isTauri();
  $("#btn-scan").onclick = scanQr;
  $("#btn-discover").onclick = discover;

  const last = loadLast();
  if (last && (last.token || last.kind)) {
    $("#reconnect-box").hidden = false;
    $("#reconnect-text").textContent = `Terakhir: ${last.name || describeTarget(last)}`;
    $("#btn-reconnect").onclick = () => connect({ ...last });
  }

  // Relay URL tersimpan.
  const savedRelay = Store.get("pointerppt.relayUrl", "");
  if (savedRelay) $<HTMLInputElement>("#inp-relay-url").value = savedRelay;

  // Tab manual
  const setMtab = (relay: boolean): void => {
    $("#mtab-lan").classList.toggle("active", !relay);
    $("#mtab-relay").classList.toggle("active", relay);
    $("#mtab-lan").setAttribute("aria-selected", String(!relay));
    $("#mtab-relay").setAttribute("aria-selected", String(relay));
    $("#form-lan").hidden = relay;
    $("#form-relay").hidden = !relay;
  };
  $("#mtab-lan").onclick = () => setMtab(false);
  $("#mtab-relay").onclick = () => setMtab(true);

  $("#form-lan").onsubmit = (e) => {
    e.preventDefault();
    const host = $<HTMLInputElement>("#inp-ip").value.trim();
    const port = Number($<HTMLInputElement>("#inp-port").value || 8787);
    if (!host) return;
    connect({ kind: "lan", host, port, secure: port === 8788, token: null });
  };
  $("#form-relay").onsubmit = (e) => {
    e.preventDefault();
    const wss = $<HTMLInputElement>("#inp-relay-url").value.trim();
    const code = $<HTMLInputElement>("#inp-relay-code").value.trim();
    if (!/^\d{6}$/.test(code)) { connectError("Kode ruang harus 6 digit angka."); return; }
    if (!wss) { connectError("Isi alamat relay dulu (wss://…)."); return; }
    Store.set("pointerppt.relayUrl", wss);
    connect({ kind: "relay", wss, code, token: null });
  };
}

function initSettings(): void {
  const speed = $<HTMLInputElement>("#set-speed"), gyroIn = $<HTMLInputElement>("#set-gyro"), vib = $<HTMLInputElement>("#set-vibrate");
  speed.value = String(settings.speed); gyroIn.value = String(settings.gyro); vib.checked = settings.vibrate;
  $("#set-speed-val").textContent = Number(settings.speed).toFixed(1) + "×";
  $("#set-gyro-val").textContent = Number(settings.gyro).toFixed(1) + "×";
  speed.oninput = () => { settings.speed = Number(speed.value); $("#set-speed-val").textContent = settings.speed.toFixed(1) + "×"; saveSettings(); };
  gyroIn.oninput = () => { settings.gyro = Number(gyroIn.value); $("#set-gyro-val").textContent = settings.gyro.toFixed(1) + "×"; saveSettings(); };
  vib.onchange = () => { settings.vibrate = vib.checked; saveSettings(); if (vib.checked) buzz(); };

  const sheet = $("#settings-sheet"), back = $("#sheet-backdrop");
  const open = () => { sheet.hidden = false; back.hidden = false; };
  const close = () => { sheet.hidden = true; back.hidden = true; };
  $("#btn-settings").onclick = open;
  $("#btn-sheet-close").onclick = close;
  back.onclick = close;
  $("#btn-disconnect").onclick = () => {
    close();
    R.manualClose = true;
    R.pin = null;
    stopGyroLoop();
    closeWs(true);
    setLaser(false);
    showScreen("screen-connect");
    toast("Terputus");
    buzz();
  };
}

/* ---------------- boot ---------------- */
if (MODE === "host") {
  initHost();
} else {
  initPad();
  initPadButtons();
  initSettings();
  initConnectScreen();
  showScreen("screen-connect");

  // QR browser: token di URL -> sambung langsung ke origin yang sama.
  const params = new URLSearchParams(location.search);
  const k = params.get("k");
  if (k) {
    const secure = location.protocol === "https:";
    const port = Number(location.port || (secure ? 8788 : 8787));
    connect({ kind: "lan", host: location.hostname, port, secure, token: k });
  } else {
    // Deep link aplikasi: pointerppt://join?... (diuraikan JS saat intent masuk, bila ada)
    const hash = new URLSearchParams(location.hash.replace(/^#/, ""));
    if (hash.get("k")) {
      const t = parseQrPayload(location.href);
      if (t) connect(t);
    }
  }
}
