---
name: build-test
description: Compiler et tester DevRes (agent WSL musl, backend Rust Tauri, front React/TS). À utiliser pour « build », « lancer les tests », « vérifier que ça compile », ou après toute modif de agent/, app/src-tauri/ ou app/src/.
---

# Compiler et tester DevRes

Le projet est côté Windows (`E:\ProjectDev\DevRes`). Depuis WSL, tout se lance via `cmd.exe /c` ou `powershell.exe` sur le chemin E:, jamais de build Linux sur `/mnt/e` (lent).

## Étapes

1. Front (typage) : `cd /mnt/e/ProjectDev/DevRes/app && cmd.exe /c "npx tsc -b"`.
2. Backend : `cd app/src-tauri && cmd.exe /c "cargo test --lib"` (8 tests). `build.rs` compile l'agent musl automatiquement (`rust-lld`, cible `x86_64-unknown-linux-musl` requise : `rustup target add x86_64-unknown-linux-musl`).
3. Agent : ses tests sont du code Linux. On compile sans exécuter côté Windows, puis on lance le binaire de test dans WSL :
   ```bash
   cd /mnt/e/ProjectDev/DevRes/agent && cmd.exe /c "cargo test --no-run --target x86_64-unknown-linux-musl"
   # lancer le binaire indiqué par cargo sur la ligne « Executable unittests src\main.rs (...) », chemin converti en / (ex. target/x86_64-unknown-linux-musl/debug/build/devres-agent/<hash>/out/devres_agent-<hash>)
   ```
4. App de debug : `cd app && cmd.exe /c "npx tauri build --debug --no-bundle"` → `app\src-tauri\target\debug\devres.exe`.

## Pièges

- Ne jamais lancer l'app de test sur le vrai profil : `DEVRES_DATA_DIR` pointe vers un dossier isolé (voir skill `verifier-ui`).
- PowerShell 5.1 : pas d'opérateur `??`, scripts .ps1 en ASCII, vérifier `$LASTEXITCODE` (les outils natifs écrivent sur stderr sans échouer).
- `sudo` dans WSL est refusé en mode auto : tester l'agent avec des commandes en lecture seule.
- `failed to build app` sans autre détail : l'app de debug est encore ouverte et verrouille `devres.exe`. Ne fermer que l'instance de debug, jamais l'app installée : `Get-Process devres | ? { $_.Path -like 'E:\ProjectDev\*' } | Stop-Process -Force`.
