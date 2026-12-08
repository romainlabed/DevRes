# Builds the signed installers (NSIS + MSI) and the updater signature.
# Output: app\src-tauri\target\release\bundle\{nsis,msi}\DevRes_<version>_x64*
# Prerequisites (once): Node.js, Rust MSVC + Visual Studio Build Tools, `rustup target add x86_64-unknown-linux-musl`,
# signing key in %USERPROFILE%\.tauri\devres.key (never commit it, never regenerate it).
# Native tools write notices to stderr: check exit codes instead. Keep this file ASCII.
$ErrorActionPreference = "Continue"
function Exec([scriptblock]$cmd) { & $cmd; if ($LASTEXITCODE -ne 0) { throw "Failed ($LASTEXITCODE): $cmd" } }

# reload PATH: tools installed by winget are missing when PowerShell is started from WSL
$env:Path = [Environment]::GetEnvironmentVariable("Path","Machine") + ";" + [Environment]::GetEnvironmentVariable("Path","User")
$key = "$env:USERPROFILE\.tauri\devres.key"
if (-not (Test-Path $key)) { throw "Signing key not found: $key" }
$env:TAURI_SIGNING_PRIVATE_KEY = Get-Content $key -Raw
$env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD = ""

Push-Location (Join-Path $PSScriptRoot "..\app")
Exec { npm ci }
Exec { npx tauri icon icon.svg }
Remove-Item -Recurse -Force src-tauri\icons\android, src-tauri\icons\ios -ErrorAction SilentlyContinue
Exec { npx tauri build }
Pop-Location
