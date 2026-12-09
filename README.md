# DevRes

<p align="center">
  <img src="docs/media/tour.webp" alt="Visite de DevRes : vue d'ensemble, mémoire, Docker, carte des fichiers, programmes installés, nettoyage et réglages WSL" width="100%">
</p>

Tableau de bord RAM et stockage pour Windows, WSL et Docker. Il montre ce qui consomme vraiment (les programmes, comparés au cache disque récupérable), ce qui dort depuis des jours, et permet de récupérer la place avec des actions **toujours confirmées**.

- **Mémoire** : RAM Windows (utilisée, en attente, compressée, `vmmemWSL`), VM WSL (programmes contre cache), services systemd, conteneurs Docker (mémoire réelle contre cache), et tous les processus Windows regroupés par application, avec recherche, tri RAM/CPU et détail par PID.
- **Stockage** : tous les volumes (un clic lance l'analyse), disques virtuels WSL (place sur Windows contre place utilisée dedans), images, volumes et cache de build Docker, caches de dev (`node_modules`, `target/`, `.venv`, `~/.cache`…), et une carte des fichiers façon WinDirStat : couleurs par dossier, zoom, masquage d'un élément au clic droit.
- **Programmes** : tout ce qui est installé (registre et Microsoft Store) avec la taille réelle, la date d'installation et la dernière utilisation (vue par DevRes, menu Démarrer, Prefetch en option). DevRes indique ce qui dépend de quoi (runtimes .NET, frameworks du Store, WSL, Docker, toolchain Rust) et met des avertissements avant chaque désinstallation, unitaire ou groupée (point de restauration, restes à la Corbeille). Les composants critiques sont bloqués par défaut. Chaque programme a son logo et sa couleur sur la carte des tailles. Trois tuiles résument ce qui mérite un coup d'œil : les programmes inutilisés, les toolchains installées en plusieurs versions (JDK, SDK .NET, Python, Node.js, Unity, SDK Android) et les mises à jour winget.
- **Nettoyage** : ce qui prend de la place sans servir, classé par niveau de risque (sans risque, à vérifier, avancé), avec sélection multiple, une explication par ligne, « ne plus proposer » et l'historique des gains.
- **Actions** :
  - vider le cache WSL ;
  - régler `.wslconfig` (avec sauvegarde ; les autres clés sont conservées) ;
  - arrêter ou supprimer des conteneurs, images et volumes ;
  - arrêter ou désactiver des services ;
  - tuer un processus ;
  - mode sparse, `fstrim`, compactage diskpart (avec UAC) ;
  - Corbeille côté Windows.
- **Assistant IA** (facultatif) : un bouton en bas à droite ouvre un panneau. L'IA (Claude, OpenAI ou Ollama en local) analyse la RAM, les caches de dev inutilisés, Docker et les doublons, puis propose un plan que vous acceptez en tout ou en partie. Trois niveaux de droits (tout demander, sûr en auto, tout en auto) ; les actions sensibles (volumes Docker, doublons, arrêt de WSL) demandent toujours, sauf si vous le désactivez. Données masquées et visibles avant l'envoi.
- **Serveur MCP** (facultatif) : branchez DevRes à Claude Code ou à un autre agent de code (`Paramètres → Serveur MCP`, commande `claude mcp add` à copier) pour une analyse rapide ou vider les caches inutilisés depuis une session de code.
- **Interface** : thème clair, sombre ou système ; français et anglais ; icône dans la barre des tâches, alertes, démarrage avec Windows. Tout est configurable.

## Installation

Télécharger `DevRes_<version>_x64-setup.exe` depuis les [releases](https://github.com/romainlabed/DevRes/releases). L'installation se fait sans droits administrateur, et l'app se met à jour toute seule.

L'installeur n'est pas signé avec un certificat de code : Windows SmartScreen affiche « Windows a protégé votre ordinateur ». Il faut cliquer sur **Informations complémentaires**, puis **Exécuter quand même**.

Prérequis : Windows 10 ou 11 avec WebView2, ce qui est le cas par défaut sur Windows 11. WSL et Docker sont facultatifs : les modules absents se masquent.

## Consommation

L'app utilise environ 360 Mo fenêtre ouverte (le moteur WebView2) et **environ 25 Mo** une fois fermée dans la barre des tâches. Dans ce mode, la fenêtre est détruite et seul le backend continue de collecter.

En arrière-plan, DevRes ne garde aucun processus ouvert dans les distributions. Un appel ponctuel est fait à chaque mesure, ce qui laisse WSL s'arrêter quand il est inactif.

## Architecture

```
app/            Tauri 2 : React/TS (src/) + Rust (src-tauri/)
agent/          devres-agent : binaire Linux statique (musl), compilé depuis Windows avec rust-lld,
                embarqué dans l'app, copié dans chaque distro (/tmp/.devres-agent-*) et lancé en root
scripts/        build.ps1 (installeurs signés), release.ps1 (release GitHub + latest.json),
                dev-shots.ps1 / shots.mjs (captures de chaque page en clair/sombre),
                demo/ (enregistrement de l'animation du README)
packaging/      modèle du manifeste winget (rempli par release.ps1)
docs/PLAN.md    plan validé
```

L'agent lit `/proc`, les cgroups, `statvfs` et le socket Docker de la distro (pour `dockerd` natif). Il ne supprime que des dossiers de cache reconnus dans `/home` et `/root`, jamais les installations d'outils comme `.vscode-server` ou `.nvm`. Docker Desktop est joint par son pipe nommé.

Les données (réglages, historique SQLite) sont dans `%APPDATA%\fr.romainlabed.devres`. Les clés d'API sont dans le Gestionnaire d'identifiants Windows.

## Développement (Windows, PowerShell)

```powershell
rustup target add x86_64-unknown-linux-musl   # une fois
cd app
npm install
npx tauri dev                                  # l'agent est compilé par build.rs
cd src-tauri; cargo test --lib                 # tests backend
```

Les tests de l'agent tournent sous Linux : `cd agent && cargo test` dans WSL ou en CI.

Captures de toutes les pages, avec un dossier de données isolé :

```powershell
cd app; npx tauri build --debug --no-bundle; cd ..
.\scripts\dev-shots.ps1
```

## Release

1. Monter la version dans `app/src-tauri/tauri.conf.json`, `app/src-tauri/Cargo.toml` et `app/package.json`, puis commiter et pousser.
2. Lancer `.\scripts\release.ps1 X.Y.Z "Notes"`. Le script compile, signe (clé dans `%USERPROFILE%\.tauri\devres.key`, à ne jamais commiter) et publie la release. Il écrit aussi le manifeste winget dans `packaging/winget/manifests/…/X.Y.Z`, à partir de `packaging/winget/template` et du SHA256 de l'installeur publié.
3. Commiter ce manifeste, puis le soumettre à `microsoft/winget-pkgs`.

## Licence

MIT
