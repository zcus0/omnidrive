# Zcus OmniDrive — build installer Windows
# Jalankan di: zcus-pc, Windows PowerShell 5.1, Run as administrator
# Satu perintah (dari folder repo zcus-omnidrive):
#   .\scripts\build-installer-windows.ps1
# Syarat: Rust stable (rustup), Node.js LTS, Visual Studio Build Tools (workload Desktop development with C++), WebView2 Runtime (biasanya sudah ada di Win11)
# Opsional runtime: WinFsp (mount), rclone, smartmontools
# Hasil: apps\desktop\src-tauri\target\release\bundle\nsis\*.exe + msi\*.msi + *.sig updater
$ErrorActionPreference = "Stop"
Set-Location (Split-Path -Parent $PSScriptRoot)
$repo = Get-Location
Write-Host "== OmniDrive Windows installer build ==" -ForegroundColor Cyan
Write-Host "Repo: $repo"

# --- 1) Cek prasyarat ---
foreach ($cmd in @("cargo","node","npm")) {
  if (-not (Get-Command $cmd -ErrorAction SilentlyContinue)) {
    throw "Perintah '$cmd' tidak ditemukan. Install dulu: Rust via https://rustup.rs , Node.js LTS via https://nodejs.org"
  }
}
Write-Host "cargo: $(cargo --version)"
Write-Host "node:  $(node --version)"

# MSVC / VS Build Tools: cari vswhere, lalu cek cl.exe
$vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
if (Test-Path $vswhere) {
  $vsPath = & $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
  if (-not $vsPath) { throw "Visual Studio Build Tools dengan workload 'Desktop development with C++' belum terinstall. Install dari https://visualstudio.microsoft.com/visual-cpp-build-tools/" }
  Write-Host "VS Build Tools: $vsPath" -ForegroundColor Green
} else {
  Write-Warning "vswhere tidak ditemukan — pastikan Visual Studio Build Tools (C++) sudah terinstall, kalau build gagal di link.exe/msvc itu penyebabnya."
}

# WebView2 Runtime: cek registry (klien & edge update) + folder runtime
$wv2 = $false
foreach ($k in @("HKLM:\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}","HKCU:\SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}")) {
  if (Test-Path $k) { $wv2 = $true }
}
if (-not $wv2 -and (Test-Path "${env:ProgramFiles(x86)}\Microsoft\EdgeWebView\Application")) { $wv2 = $true }
if (-not $wv2) { throw "WebView2 Runtime tidak ditemukan. Install 'Evergreen WebView2 Runtime' dari https://developer.microsoft.com/microsoft-edge/webview2/ (Win11 biasanya sudah punya.)" }
Write-Host "WebView2 Runtime: OK" -ForegroundColor Green

foreach ($opt in @("rclone","smartctl")) {
  if (-not (Get-Command $opt -ErrorAction SilentlyContinue)) { Write-Warning "$opt tidak ditemukan (opsional, cuma dibutuhkan runtime untuk cloud mount / SMART scan)." }
}

# --- 2) Signer keypair (sekali saja) + tempel pubkey otomatis ---
$keyPath = "$env:USERPROFILE\.tauri\omnidrive.key"
$pubPath = "$keyPath.pub"
Push-Location apps\desktop
if (-not (Test-Path $keyPath)) {
  Write-Host "Generate Tauri signer keypair baru di $keyPath ..." -ForegroundColor Yellow
  npm run tauri signer generate -- -w $keyPath
  Write-Host "SIMPAN file .key itu aman + backup di luar PC. Kehilangannya = auto-update rilis berikutnya tidak bisa ditandatangani key yang sama." -ForegroundColor Yellow
} else {
  Write-Host "Signer key sudah ada: $keyPath (dipakai ulang, tidak generate baru)" -ForegroundColor Green
}
Pop-Location

$confPath = "apps\desktop\src-tauri\tauri.conf.json"
if (Test-Path $pubPath) {
  $pubkey = (Get-Content $pubPath -Raw).Trim()
  $confRaw = Get-Content $confPath -Raw
  if ($confRaw -match "PLACEHOLDER_REPLACE_WITH_TAURI_SIGNER_PUBKEY_BEFORE_RELEASE") {
    Copy-Item $confPath "$confPath.bak" -Force
    Write-Host "Backup config: $confPath.bak"
    $confRaw = $confRaw -replace "PLACEHOLDER_REPLACE_WITH_TAURI_SIGNER_PUBKEY_BEFORE_RELEASE", $pubkey
    Set-Content $confPath $confRaw -Encoding UTF8
    Write-Host "Pubkey updater otomatis ditempel ke tauri.conf.json" -ForegroundColor Green
  } elseif ($confRaw -match [regex]::Escape($pubkey)) {
    Write-Host "Pubkey di tauri.conf.json sudah cocok dengan keypair lokal." -ForegroundColor Green
  } else {
    Write-Warning "tauri.conf.json punya pubkey lain (bukan placeholder, bukan keypair lokal). Tidak ditimpa. Kalau ini bukan keypair rilis resmi, samakan manual sebelum build."
  }
} else {
  Write-Warning "File public key tidak ditemukan: $pubPath — updater tidak akan aktif. Generate ulang keypair atau tempel pubkey manual ke plugins.updater.pubkey."
}
if (-not $env:TAURI_SIGNING_PRIVATE_KEY) { $env:TAURI_SIGNING_PRIVATE_KEY = $keyPath }
if (-not $env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD) { $env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD = "" }

# --- 3) Build frontend + Tauri bundle (NSIS + MSI sesuai tauri.conf.json) ---
Push-Location apps\desktop
npm install
npm run build
npm run tauri build
Pop-Location

# --- 4) Hasil ---
Write-Host "== SELESAI. Installer di apps\desktop\src-tauri\target\release\bundle\ ==" -ForegroundColor Green
$results = Get-ChildItem apps\desktop\src-tauri\target\release\bundle -Recurse -Include *.exe,*.msi,*.sig -ErrorAction SilentlyContinue
if ($results) {
  $results | ForEach-Object { "{0,10:N0} bytes  {1}" -f $_.Length, $_.FullName }
} else {
  Write-Warning "Tidak ada .exe/.msi ditemukan — cek output build di atas."
}
