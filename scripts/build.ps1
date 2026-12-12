# PointerPPT — build lengkap: TypeScript -> tes Rust -> installer .exe -> APK Android.
# Syarat: Rust, Node, Android SDK+NDK (ANDROID_HOME), JDK 17+.
# Pakai: powershell -ExecutionPolicy Bypass -File scripts\build.ps1 [-SkipAndroid] [-SkipExe]
param(
    [switch]$SkipAndroid,
    [switch]$SkipExe
)
$ErrorActionPreference = "Stop"
$root = Split-Path $PSScriptRoot -Parent
$dist = Join-Path $root "dist"
New-Item -ItemType Directory -Force -Path $dist | Out-Null

Push-Location (Join-Path $root "apps/desktop")
try {
    if (-not (Test-Path node_modules)) { npm install --no-audit --no-fund }
    npm run build:web
    if ($LASTEXITCODE -ne 0) { throw "build:web gagal" }
} finally { Pop-Location }

Push-Location $root
try {
    cargo test -p pointer-core -p pointer-host -p pointer-relay
    if ($LASTEXITCODE -ne 0) { throw "cargo test gagal" }

    if (-not $SkipExe) {
        Push-Location apps/desktop
        try { npx tauri build; if ($LASTEXITCODE -ne 0) { throw "tauri build gagal" } }
        finally { Pop-Location }
        $bundle = Join-Path $root "target/release/bundle"
        $nsis = Get-ChildItem (Join-Path $bundle "nsis") -Filter *.exe | Select-Object -First 1
        $msi = Get-ChildItem (Join-Path $bundle "msi") -Filter *.msi | Select-Object -First 1
        if ($nsis) { Copy-Item $nsis.FullName (Join-Path $dist "PointerPPT-Windows-Setup-v0.1.0.exe") }
        if ($msi) { Copy-Item $msi.FullName (Join-Path $dist "PointerPPT-Windows-v0.1.0.msi") }
        Write-Host "Installer disalin ke $dist"
    }

    if (-not $SkipAndroid) {
        if (-not $env:ANDROID_HOME) { throw "ANDROID_HOME belum di-set (folder SDK Android)." }
        if (-not $env:NDK_HOME) { throw "NDK_HOME belum di-set (folder NDK di dalam SDK)." }
        Push-Location apps/desktop
        try {
            $env:CARGO_ENCODED_RUSTFLAGS = "-Clink-arg=-Wl,-z,max-page-size=16384"
            npx tauri android build --apk; if ($LASTEXITCODE -ne 0) { throw "android build universal gagal" }
            npx tauri android build --apk --target aarch64; if ($LASTEXITCODE -ne 0) { throw "android build arm64 gagal" }
        }
        finally { Pop-Location }
        $apkOut = Join-Path $root "apps/desktop/src-tauri/gen/android/app/build/outputs/apk"
        $apk64 = Get-ChildItem $apkOut -Recurse -Filter *.apk | Where-Object { $_.Name -like "*arm64*" } | Select-Object -First 1
        $apkUniv = Get-ChildItem $apkOut -Recurse -Filter *.apk | Where-Object { $_.Name -like "*universal*" } | Select-Object -First 1
        if ($apk64) { Copy-Item $apk64.FullName (Join-Path $dist "PointerPPT-Android-arm64-v0.1.0.apk") }
        if ($apkUniv) { Copy-Item $apkUniv.FullName (Join-Path $dist "PointerPPT-Android-universal-v0.1.0.apk") }
        Write-Host "APK disalin ke $dist"
    }
    Write-Host "SELESAI. Artefak di $dist"
} finally { Pop-Location }
