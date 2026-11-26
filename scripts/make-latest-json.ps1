# Pakai: .\scripts\make-latest-json.ps1 -Version 0.2.0 -BaseUrl https://github.com/zcus0/omnidrive/releases/download/v0.2.0 -AssetsDir release-assets -OutFile latest.json
param([Parameter(Mandatory=$true)][string]$Version,[Parameter(Mandatory=$true)][string]$BaseUrl,[Parameter(Mandatory=$true)][string]$AssetsDir,[string]$OutFile="latest.json")
$platforms = [ordered]@{}
$win = Get-ChildItem $AssetsDir -Recurse -Include *.exe | Select-Object -First 1
if ($win) { $sig = ""; if (Test-Path "$($win.FullName).sig") { $sig = (Get-Content "$($win.FullName).sig" -Raw).Trim() }; $platforms["windows-x86_64"] = @{ signature=$sig; url="$BaseUrl/$($win.Name)" } }
$lin = Get-ChildItem $AssetsDir -Recurse -Include *.AppImage | Select-Object -First 1
if ($lin) { $sig = ""; if (Test-Path "$($lin.FullName).sig") { $sig = (Get-Content "$($lin.FullName).sig" -Raw).Trim() }; $platforms["linux-x86_64"] = @{ signature=$sig; url="$BaseUrl/$($lin.Name)" } }
$data = [ordered]@{ version=$Version; notes="OmniDrive $Version"; pub_date=(Get-Date).ToUniversalTime().ToString("yyyy-MM-ddTHH:mm:ssZ"); platforms=$platforms }
$data | ConvertTo-Json -Depth 5 | Set-Content $OutFile -Encoding UTF8
Write-Host "latest.json ditulis ke $OutFile"
