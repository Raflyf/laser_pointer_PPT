# Pointer PPT

Remote presentasi dari HP untuk PowerPoint di Windows: touchpad, laser pointer, dan kendali gyro — terhubung lewat QR code, tanpa kabel.

**Versi 0.1.0** adalah rilis pertama hasil migrasi total dari Python/Flask ke Rust. Satu basis kode menghasilkan tiga bentuk: aplikasi desktop Windows (`.exe`), aplikasi Android (`.apk`), dan halaman web remote untuk browser HP.

## Unduh (GitHub Release)

Semua aset dirilis bersama dalam satu rilis:

| Berkas | Isi |
|---|---|
| `PointerPPT-Windows-Setup-v0.1.0.exe` | Installer Windows (NSIS) — disarankan |
| `PointerPPT-Windows-v0.1.0.msi` | Installer Windows alternatif (MSI) |
| `PointerPPT-Android-arm64-v0.1.0.apk` | Aplikasi Android release untuk HP modern 64-bit (rekomendasi; .so ter-strip + LTO) |
| `PointerPPT-Android-universal-v0.1.0.apk` | Aplikasi Android release universal untuk semua HP termasuk jadul 32-bit & emulator |

Kompatibilitas Android: **7.0 (API 24) sampai versi terbaru** — pola dual-APK yang sama seperti proyek Ferric. Hampir semua HP modern pakai `arm64`; HP jadul 32-bit (Android 7–9) atau emulator pakai `universal`. Frontend dikompilasi ke ES2019 agar WebView bawaan HP lama tetap menjalankan touchpad/gyro. Aplikasi lama pun bisa memakai halaman web remote (PWA) tanpa APK bila WebView-nya sangat tua.

Butuh Microsoft Edge WebView2 di Windows lama? Installer menyertakan bootstrapper-nya.

## Cara pakai

1. Pasang aplikasi host di laptop, buka PowerPoint, tekan **F5**.
2. Panel host menampilkan QR. Pindai dari kamera HP (browser langsung terbuka & terhubung) atau dari tombol pindai di aplikasi Android.
3. Kendalikan dari HP: geser touchpad untuk kursor, ketuk untuk klik, dua jari untuk gulir, miringkan HP untuk gyro, tombol besar untuk slide berikutnya/sebelumnya.

### Mode sambungan

| Mode | Jaringan | Keterangan |
|---|---|---|
| Wi-Fi lokal | Laptop & HP satu Wi-Fi/hotspot | Langsung jalan, tercepat. QR memakai HTTPS agar gyro berfungsi di browser. |
| Tailscale / VPN | Jaringan apa pun | Pasang Tailscale (gratis) di laptop & HP, masuk tailnet yang sama. Panel host otomatis mendeteksi alamat 100.x dan QR dibuat darinya. |
| Internet (relay) | Jaringan apa pun | Laptop & HP sama-sama menyambung keluar ke server relay kecil. Deploy dari folder `relay/` (Docker/Fly/VPS), tempel alamatnya di panel host, pindai QR dari aplikasi Android. |

Tanpa kamera: aplikasi Android bisa **mencari host di Wi-Fi** (mDNS) atau mengetik IP/kode manual. Sambungan non-QR memakai **PIN 6 digit** — angka yang sama tampil di laptop dan HP, ketuk "Angka sama — Pasangkan" hanya bila sama persis.

Di browser, halaman remote bisa dipasang ke home screen HP (ikon PointerPPT, "Add to Home Screen") tanpa APK.

## Fitur

- **Touchpad**: gerakan relatif dengan akselerasi, ketuk = klik kiri, ketuk dua kali = klik kanan, dua jari = gulir dengan momentum, tahan & geser = seret berkas.
- **Gyro**: miringkan HP untuk menggerakkan kursor, dengan kalibrasi titik tengah, deadzone, dan smoothing.
- **Laser layar**: titik laser merah mengikuti kursor di seluruh layar laptop. **Laser PPT**: hotkey bawaan PowerPoint (Ctrl+L).
- **Navigasi slide**: berikutnya/sebelumnya (tombol jempol besar), Mulai (F5), Keluar (Esc), layar hitam (B).
- **Status PPT**: panel host & HP tahu saat PowerPoint sedang berjalan.
- **Token akses**: QR membawa token acak per sesi; ganti token kapan saja dari panel host dan semua HP lama terputus.
- **Sambung ulang otomatis** dengan backoff saat jaringan putus; gerakan basi tidak ditumpuk.

## Keamanan

- Host hanya menjalankan perintah dari sesi yang terautentikasi (token master dari QR, atau token perangkat hasil pairing PIN). Frame pertama wajib auth; sambungan tanpa auth ditutup setelah 5 detik / 3 percobaan.
- Relay buta terhadap isi: hanya meneruskan frame antar satu host dan satu remote per kode ruang 6 digit. Token tetap diperiksa host di dalam payload.
- PIN pairing lewat mDNS bersifat perbandingan visual (seperti numeric comparison Bluetooth) — jalur QR dengan token adalah jalur utama yang direkomendasikan.
- Server HTTPS memakai sertifikat self-signed yang dibuat saat aplikasi jalan (untuk sensor gyro browser); peringatan "not private" di browser adalah hal normal untuk mode ini. Aplikasi Android tidak butuh langkah itu.

Ringkasan ancaman jujur: mode relay mengandalkan keamanan kode ruang + token; siapa pun yang memegang QR/token yang sama bisa mengendalikan. Jangan tampilkan QR ke publik saat mode presentasi sensitif.

## Build di GitHub Actions

Setiap push ke `main` menjalankan tes Rust, build installer Windows, dan build APK. Push tag `v*` (mis. `v0.1.0`) membuat **satu GitHub Release** berisi installer desktop dan APK sekaligus.

Build lokal (Windows, butuh Rust + Node + Android SDK/NDK + JDK 17+):

```powershell
powershell -ExecutionPolicy Bypass -File scripts\build.ps1
# hasil: dist\PointerPPT-Windows-Setup-v0.1.0.exe, dist\PointerPPT-Android-v0.1.0.apk
```

Urutan penting: frontend TypeScript dikompilasi dulu (`npm run build:web` di `apps/desktop`), baru Rust di-build — file JS hasil tsc ter-embed ke binary host. Tauri menjalankan langkah ini otomatis lewat `beforeBuildCommand`.

## Deploy relay

Relay adalah server WebSocket Rust kecil (`pointer-relay`) yang memasangkan satu host + satu remote per kode ruang.

```bash
# Docker (VPS)
docker build -f relay/Dockerfile -t pointer-relay .
docker run -d -p 8787:8787 -e PORT=8787 pointer-relay

# Fly.io (region Singapore)
fly launch --config relay/fly.toml --no-deploy
fly deploy --config relay/fly.toml
```

Lalu tempel `wss://<domain-relay>/` ke panel host (tab Internet). Lihat `relay/render.yaml` untuk alternatif Render gratis.

## Struktur proyek

```
pointer_PPT/
├── Cargo.toml                 # workspace Rust
├── crates/
│   ├── pointer-core/          # protokol v1, payload QR, token/PIN
│   ├── pointer-host/          # server LAN/HTTPS+WS, injeksi input Windows, mDNS, klien relay
│   └── pointer-relay/         # server relay (binary, deployable)
├── apps/
│   ├── web/                   # frontend TypeScript bersama (host console + remote + overlay laser)
│   └── desktop/               # aplikasi Tauri (Windows .exe + Android .apk)
│       └── src-tauri/gen/android/  # proyek Android hasil generate (termasuk di repo)
├── relay/                     # Dockerfile + fly.toml + render.yaml
├── scripts/build.ps1          # build lokal lengkap ke dist/
└── .github/workflows/build.yml
```

## Teknologi

- **Desktop/Android shell**: Tauri v2 (satu kode Rust + WebView)
- **Host**: Rust, Axum (HTTP/WS), Enigo (SendInput Windows), mdns-sd, qrcode
- **Relay**: Rust, Axum WebSocket — meneruskan frame opaque, tanpa penyimpanan
- **Frontend**: TypeScript strict, tanpa framework (sengaja: satu berkas, nol bundler)
- **Transport**: WebSocket (LAN langsung / Tailscale / relay)

## Lisensi

Pengembangan pribadi. Gunakan dengan bijak — alat kendali jarak jauh yang sah untuk presentasi sendiri.
