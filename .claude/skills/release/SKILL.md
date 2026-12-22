---
name: release
description: Publier une version de DevRes (installeurs signés, release GitHub, latest.json pour la mise à jour auto, manifeste winget). À utiliser pour « faire une release », « publier », « sortir la version X », « mettre à jour winget ».
---

# Publier une version de DevRes

## Étapes

1. Monter la version dans `app/src-tauri/tauri.conf.json`, `app/src-tauri/Cargo.toml` et `app/package.json`. Proposer le commit (`Chore: Bump version to X.Y.Z`) et attendre l'accord ; pousser.
2. Le dépôt `romainlabed/DevRes` doit être public, sinon l'updater des apps installées ne peut pas télécharger `latest.json`.
3. `powershell.exe -NoProfile -ExecutionPolicy Bypass -File 'E:\ProjectDev\DevRes\scripts\release.ps1' X.Y.Z "Notes"`.
   Il vérifie que tout est commité et poussé, appelle `scripts\build.ps1` (NSIS + MSI signés), crée la release avec l'installeur, son `.sig`, `latest.json` et le MSI. Il écrit ensuite le manifeste winget dans `packaging/winget/manifests/r/romainlabed/DevRes/X.Y.Z/`, à partir de `packaging/winget/template/` (`__VERSION__`, `__SHA256__`).
4. winget : vérifier avec `winget validate --manifest <dossier>`, proposer le commit du manifeste, puis soumettre une PR à `microsoft/winget-pkgs` (assignee `@me`, sans attribution Claude).

## Pièges

- Lancer `release.ps1` depuis le checkout principal, sur `main` à jour. Le push en SSH et `gh` passent par WSL (`git -C /mnt/e/ProjectDev/DevRes push origin <branche>`).
- Git Windows n'a pas d'identité : reprendre celle du dernier commit par `GIT_AUTHOR_*`/`GIT_COMMITTER_*`, transmis à `git.exe` avec `WSLENV`.
- Le titre de la release dit « Atlas », les fichiers restent `DevRes_X.Y.Z_*` tant que `productName` ne change pas.
- Version aussi dans `app/package-lock.json` et `app/src-tauri/Cargo.lock`. Mettre à jour le README (nouveautés, visuels : skill `readme-demo`) avant.

- Ne jamais écrire le SHA256 à la main : chaque build change l'installeur. Le modèle se lit avec `-Encoding UTF8` (PowerShell 5.1 lit sinon de l'ANSI et casse les accents).

- Clé de signature : `%USERPROFILE%\.tauri\devres.key` (mot de passe vide). Ne jamais la commiter ni la régénérer : la clé publique est dans `tauri.conf.json`, en changer casse la mise à jour des installations existantes.
- `gh` : celui de Windows s'il existe, sinon celui de WSL (déjà connecté), avec conversion des chemins via `wslpath`.
