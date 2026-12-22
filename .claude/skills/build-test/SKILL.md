---
name: build-test
description: Compiler et tester DevRes (agent WSL musl, backend Rust Tauri, front React/TS). À utiliser pour « build », « lancer les tests », « vérifier que ça compile », ou après toute modif de agent/, app/src-tauri/ ou app/src/.
---

# Compiler et tester DevRes

Le projet est côté Windows (`E:\ProjectDev\DevRes`). Depuis WSL, tout se lance via `cmd.exe /c` ou `powershell.exe` sur le chemin E:, jamais de build Linux sur `/mnt/e` (lent).

## Étapes

1. Front (typage) : `cd /mnt/e/ProjectDev/DevRes/app && cmd.exe /c "npx tsc -b"`.
2. Backend : `cd app/src-tauri && cmd.exe /c "cargo test --lib"` (57 tests : politique des droits IA, doublons, contrôles MCP…). `build.rs` compile l'agent musl automatiquement (`rust-lld`, cible `x86_64-unknown-linux-musl` requise : `rustup target add x86_64-unknown-linux-musl`).
3. Agent : ses tests sont du code Linux. On compile sans exécuter côté Windows, puis on lance le binaire de test dans WSL :
   ```bash
   cd /mnt/e/ProjectDev/DevRes/agent && cmd.exe /c "cargo test --no-run --target x86_64-unknown-linux-musl"
   # lancer le binaire indiqué par cargo sur la ligne « Executable unittests src\main.rs (...) », chemin converti en / (ex. target/x86_64-unknown-linux-musl/debug/build/devres-agent/<hash>/out/devres_agent-<hash>)
   ```
4. App de debug : `cd app && cmd.exe /c "npx tauri build --debug --no-bundle"` → `app\src-tauri\target\debug\devres.exe`.

## Tester le serveur MCP (sans client)

L'app de debug lancée avec `DEVRES_DATA_DIR` (skill `verifier-ui`) et `"mcp": {"enabled": true, "port": 28417, "actions": true}` dans `%TEMP%\devres-test\settings.json`. Depuis WSL (réseau `mirrored`), `curl` sur `http://127.0.0.1:28417/mcp` :
1. Jeton : le lire par CDP sans l'afficher, `TOK=$(node ev.mjs 'window.__TAURI_INTERNALS__.invoke("mcp_info").then(x=>x.token)' | tr -d '"')` (`ev.mjs` = un `Runtime.evaluate` sur le port 9223).
2. `initialize` (garder l'en-tête `Mcp-Session-Id`), `notifications/initialized` → 202, `tools/list`, `tools/call list_cleanups`. Sans jeton → 401, `Origin` étranger → 403.
3. Élicitation : `initialize` avec `"capabilities":{"elicitation":{}}`, `execute_actions` en `curl -N` en arrière-plan, lire l'id `devres-elicit-…` dans le flux SSE, puis POSTer `{"jsonrpc":"2.0","id":"<id>","result":{"action":"decline"}}` (ou `accept` + `"content":{"confirm":true}`) ; le résultat arrive sur le flux.
4. Actions sensibles : uniquement sur des fichiers de test créés pour l'occasion (`find_duplicates` sur un dossier de `%TEMP%`), jamais sur un vrai VHDX ou volume.

## Tester l'assistant IA sans clé ni appel payant

App de debug isolée, réglages `ai.provider = "ollama"` et `ai.ollama_url = "http://127.0.0.1:11999"`, avec un petit serveur Node lancé côté Windows sur ce port. Il répond à chaque POST `/api/chat` par le tour suivant d'une liste écrite d'avance : `{"message":{"role":"assistant","content":"…","tool_calls":[{"function":{"name":"propose_plan","arguments":{"summary":"…","items":[{"id":"slow:<app>","reason":"…"}]}}}]}}`, puis un texte seul pour finir. Les vrais outils s'exécutent, et leurs résultats se lisent dans le POST suivant (`role: "tool"`).
- Un id n'est accepté que si un outil de lecture l'a donné avant, dans le même scénario.
- Cible des actions : un programme créé pour le test (copie de `node.exe` renommée, en boucle), jamais une vraie app. Remettre les réglages à la fin.

## Pièges

- `tauri build` modifie `app/tsconfig.tsbuildinfo` et les fins de ligne de `app/src-tauri/gen/` : `git.exe checkout -- app/tsconfig.tsbuildinfo app/src-tauri/gen` avant de préparer un commit.
- Les sources sont en CRLF : un script d'édition doit garder les fins de ligne.
- Ne jamais lancer l'app de test sur le vrai profil : `DEVRES_DATA_DIR` pointe vers un dossier isolé (voir skill `verifier-ui`).
- PowerShell 5.1 : pas d'opérateur `??`, scripts .ps1 en ASCII, vérifier `$LASTEXITCODE` (les outils natifs écrivent sur stderr sans échouer).
- `sudo` dans WSL est refusé en mode auto : tester l'agent avec des commandes en lecture seule.
- `failed to build app` sans autre détail : l'app de debug est encore ouverte et verrouille `devres.exe`. Ne fermer que l'instance de debug, jamais l'app installée : `Get-Process devres | ? { $_.Path -like 'E:\ProjectDev\*' } | Stop-Process -Force`.
- Port MCP : rester hors de la plage éphémère Linux (`cat /proc/sys/net/ipv4/ip_local_port_range`, ici 44620-48715). En réseau `mirrored`, WSL réserve aussi ces ports côté Windows (bind → os error 10048 sans processus visible). Défaut : 28417.
