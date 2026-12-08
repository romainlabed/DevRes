# Runs the debug build with an isolated data folder and takes screenshots of every page.
# Usage (from the repo root, PowerShell): .\scripts\dev-shots.ps1 [outDir]
param([string]$Out = "$env:TEMP\devres-shots")
$ErrorActionPreference = "Continue"
$data = "$env:TEMP\devres-test"
New-Item -ItemType Directory -Force $data | Out-Null
if (-not (Test-Path "$data\settings.json")) {
  '{"autostart": false, "alerts": {"enabled": false}}' | Set-Content -Encoding ASCII "$data\settings.json"
}
$exe = Join-Path $PSScriptRoot "..\app\src-tauri\target\debug\devres.exe"
$env:DEVRES_DATA_DIR = $data
$env:WEBVIEW2_USER_DATA_FOLDER = "$data\webview"  # own WebView2 process, even if the installed app runs
$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = "--remote-debugging-port=9223"
$p = Start-Process $exe -PassThru
$boot = if ($env:SHOTS_BOOT) { [int]$env:SHOTS_BOOT } else { 12 }
Start-Sleep -Seconds $boot
node (Join-Path $PSScriptRoot "shots.mjs") $Out 9223
Stop-Process -Id $p.Id -Force
