<#
Downloads the optional tools that are bundled into the installer, so end users
never have to install anything themselves.

  - rclone      (MIT)      -> cloud providers (Google Drive, OneDrive, S3, …)
  - smartmontools (GPLv2)  -> SMART data for the Scanner page

Usage:
  pwsh -File scripts/fetch-optional-tools.ps1
  pwsh -File scripts/fetch-optional-tools.ps1 -Force   # re-download

The binaries land in apps/desktop/src-tauri/resources/tools/<tool>/ and are
picked up by `bundle.resources` in tauri.conf.json.
#>
param(
    [switch]$Force,
    [string]$ToolsDir = ""
)

$ErrorActionPreference = "Stop"
$repoRoot = Split-Path -Parent $PSScriptRoot
if (-not $ToolsDir) {
    $ToolsDir = Join-Path $repoRoot "apps\desktop\src-tauri\resources\tools"
}
$work = Join-Path ([System.IO.Path]::GetTempPath()) ("omnidrive-tools-" + [System.IO.Path]::GetRandomFileName())
New-Item -ItemType Directory -Force -Path $work | Out-Null
New-Item -ItemType Directory -Force -Path $ToolsDir | Out-Null

function Find-7z {
    $candidates = @(
        "$env:ProgramFiles\7-Zip\7z.exe",
        "${env:ProgramFiles(x86)}\7-Zip\7z.exe",
        "7z.exe", "7za.exe"
    )
    foreach ($c in $candidates) {
        if (Test-Path $c) { return $c }
        $cmd = Get-Command $c -ErrorAction SilentlyContinue
        if ($cmd) { return $cmd.Source }
    }
    return $null
}

function Assert-Hash($file, $expected, $algo) {
    if (-not $expected) { return }
    $actual = (Get-FileHash -Path $file -Algorithm $algo).Hash.ToLower()
    if ($actual -ne $expected.ToLower()) {
        throw "Checksum mismatch for $(Split-Path -Leaf $file): expected $expected, got $actual"
    }
}

# ---------------------------------------------------------------- rclone
$rcloneVersion = "v1.76.0"
$rcloneZip = Join-Path $work "rclone.zip"
$rcloneUrl = "https://downloads.rclone.org/$rcloneVersion/rclone-$rcloneVersion-windows-amd64.zip"
$rcloneTarget = Join-Path $ToolsDir "rclone"
$sevenZip = Find-7z

if (-not (Test-Path (Join-Path $rcloneTarget "rclone.exe")) -or $Force) {
    Write-Host "Downloading rclone $rcloneVersion ..." -ForegroundColor Cyan
    Invoke-WebRequest -Uri $rcloneUrl -OutFile $rcloneZip
    $sums = Invoke-WebRequest -Uri "https://downloads.rclone.org/$rcloneVersion/SHA256SUMS" -UseBasicParsing
    $line = ($sums -split "`n" | Where-Object { $_ -match "rclone-$rcloneVersion-windows-amd64\.zip" } | Select-Object -First 1)
    if ($line) {
        $expected = ($line -split "\s+")[0]
        Assert-Hash $rcloneZip $expected "SHA256"
        Write-Host "  checksum OK ($expected)" -ForegroundColor Green
    }
    $extract = Join-Path $work "rclone"
    Expand-Archive -Path $rcloneZip -DestinationPath $extract -Force
    $exe = Get-ChildItem -Path $extract -Recurse -Filter "rclone.exe" | Select-Object -First 1
    if (-not $exe) { throw "rclone.exe not found in the archive" }
    New-Item -ItemType Directory -Force -Path $rcloneTarget | Out-Null
    Copy-Item $exe.FullName (Join-Path $rcloneTarget "rclone.exe") -Force
    Write-Host "  -> $rcloneTarget\rclone.exe" -ForegroundColor Green
} else {
    Write-Host "rclone already bundled (use -Force to refresh)" -ForegroundColor DarkGray
}

# ------------------------------------------------------- smartmontools
$smtVersion = "7.5"
$smtExe = Join-Path $work "smartmontools-setup.exe"
$smtUrl = "https://github.com/smartmontools/smartmontools/releases/download/RELEASE_7_5/smartmontools-$smtVersion.win32-setup.exe"
$smtTarget = Join-Path $ToolsDir "smartmontools"

if (-not (Test-Path (Join-Path $smtTarget "smartctl.exe")) -or $Force) {
    Write-Host "Downloading smartmontools $smtVersion ..." -ForegroundColor Cyan
    Invoke-WebRequest -Uri $smtUrl -OutFile $smtExe
    $md5 = (Invoke-WebRequest -Uri "$smtUrl.md5" -UseBasicParsing).Content.Trim().Split(" ")[0]
    Assert-Hash $smtExe $md5 "MD5"
    Write-Host "  checksum OK ($md5)" -ForegroundColor Green
    if (-not $sevenZip) {
        throw "7-Zip is required to extract smartctl.exe from the installer (install 7-Zip or copy smartctl.exe manually into $smtTarget)"
    }
    $extract = Join-Path $work "smt"
    & $sevenZip e $smtExe "bin/smartctl.exe" "-o$extract" -y | Out-Null
    $exe = Join-Path $extract "smartctl.exe"
    if (-not (Test-Path $exe)) { throw "smartctl.exe not found inside the smartmontools installer" }
    New-Item -ItemType Directory -Force -Path $smtTarget | Out-Null
    Copy-Item $exe (Join-Path $smtTarget "smartctl.exe") -Force
    Write-Host "  -> $smtTarget\smartctl.exe" -ForegroundColor Green
} else {
    Write-Host "smartmontools already bundled (use -Force to refresh)" -ForegroundColor DarkGray
}

Remove-Item -Recurse -Force $work -ErrorAction SilentlyContinue
Write-Host ""
Write-Host "Tools ready. They are bundled into the installer and picked up by the app automatically." -ForegroundColor Green
Write-Host "  rclone       : $rcloneTarget"
Write-Host "  smartmontools: $smtTarget"
