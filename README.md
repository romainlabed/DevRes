<h1 align="center"><img src="app/src-tauri/icons/128x128.png" width="56" alt=""><br>Atlas</h1>

<p align="center">
  <b>Voyez ce qui ralentit et remplit votre PC, et réglez-le en un clic.</b><br>
  Processeur, mémoire, carte graphique et disques, pour Windows, WSL et Docker.
</p>

<p align="center">
  <a href="https://github.com/romainlabed/DevRes/releases/latest"><b>Télécharger Atlas pour Windows</b></a>
</p>

<p align="center">
  <img src="docs/media/tour.webp" alt="Visite d'Atlas : vue d'ensemble, processeur, carte graphique, mémoire, carte des fichiers, programmes, nettoyage, profils et styles" width="100%">
</p>

> Atlas s'appelait DevRes jusqu'à la version 0.6. Le dépôt, l'installeur et l'entrée du menu Démarrer gardent ce nom pour l'instant : la mise à jour se fait toute seule, avec vos réglages et votre historique.

## Nouveautés de la version 1.1

- **L'assistant est votre agent de code** : Claude Code, Codex ou Antigravity, installé dans WSL, avec votre abonnement et sans clé d'API. L'agent, le modèle et l'effort se choisissent dans le panneau.
- **Trois accès** : Demander, Automatique ou Accès total. L'agent utilise les outils d'Atlas et ses propres commandes, Windows compris.

## Nouveautés de la version 1.0

| | |
|---|---|
| <img src="docs/media/cpu.webp" alt="Page Processeur"><br>**Processeur** : qui l'utilise, cœur par cœur, avec 7 jours d'historique et la température. Donnez la priorité à une app, freinez les autres. | <img src="docs/media/gpu.webp" alt="Page Carte graphique"><br>**Carte graphique** : charge, mémoire vidéo, température et programmes, pour chaque carte du PC. |
| <img src="docs/media/memory.webp" alt="Page Mémoire"><br>**Mémoire** : un clic sur le graphique montre les programmes qui tournaient à cet instant. | <img src="docs/media/profiles.webp" alt="Page Profils"><br>**Profils** : Jeu, Travail, Détente… Un clic ferme, arrête ou lance ce qu'il faut, et l'app prend les couleurs du profil. |
| <img src="docs/media/styles.webp" alt="Choix du style"><br>**Styles** : 18 styles prêts à l'emploi, ou vos deux couleurs et votre fond. | <img src="docs/media/cleanup.webp" alt="Page Nettoyage"><br>**Nettoyage** : ce qui prend de la place sans servir, du plus sûr au plus délicat. |

Aussi dans cette version :

- **Vue d'ensemble refaite** : les pourcentages en grand sur leur graphique, l'activité du PC en courbes, en pistes ou en chaleur, le réseau et les disques en direct.
- **Tâches automatiques** : « quand la mémoire dépasse 80 % pendant 5 min », Atlas vous prévient, vide le cache WSL ou propose un profil. Aucune n'est active au départ.
- **Assistant IA plus utile** : il lit l'historique, explique un ralentissement, ralentit ou ferme un programme, prépare un profil ou une tâche.
- **Notifications Windows** : un clic ouvre la bonne page.
- **Nouveau nom et nouveau logo.**

## Tout ce que fait Atlas

- **Vue d'ensemble** : processeur, mémoire, carte graphique et stockage en un coup d'œil, avec les programmes les plus gourmands. Vert sous 50 %, orange à partir de 50 %, rouge à partir de 80 %.
- **Processeur** : usage par programme et par cœur, WSL et Docker compris, sur 7 jours. Température si le PC la fournit. Les apps prioritaires passent avant les autres, les apps freinées cèdent la place quand le processeur sature.
- **Carte graphique** : charge par moteur, mémoire vidéo, température, ventilateur, et consommation sur les cartes NVIDIA.
- **Mémoire** : RAM Windows (utilisée, en attente, compressée, `vmmemWSL`), VM WSL (programmes contre cache), services systemd, conteneurs Docker (mémoire réelle contre cache), et tous les processus Windows regroupés par application, avec recherche, tri RAM/CPU, détail par PID et historique de 7 jours.
- **Stockage** : tous les volumes (un clic lance l'analyse), disques virtuels WSL (place sur Windows contre place utilisée dedans), images, volumes et cache de build Docker, caches de dev (`node_modules`, `target/`, `.venv`, `~/.cache`…), et une carte des fichiers façon WinDirStat : couleurs par dossier, zoom, masquage d'un élément au clic droit.
- **Programmes** : tout ce qui est installé (registre et Microsoft Store) avec la taille réelle, la date d'installation et la dernière utilisation (vue par Atlas, menu Démarrer, Prefetch en option). Atlas indique ce qui dépend de quoi (runtimes .NET, frameworks du Store, WSL, Docker, toolchain Rust) et met des avertissements avant chaque désinstallation, unitaire ou groupée (point de restauration, restes à la Corbeille). Les composants critiques sont bloqués par défaut. Chaque programme a son logo et sa couleur sur la carte des tailles. Trois tuiles résument ce qui mérite un coup d'œil : les programmes inutilisés, les toolchains installées en plusieurs versions (JDK, SDK .NET, Python, Node.js, Unity, SDK Android) et les mises à jour winget.
- **Profils** : fermer des apps (toujours normalement, jamais de force), arrêter ou mettre en pause des conteneurs, arrêter WSL s'il ne sert pas, vider le cache, régler les priorités, lancer des apps ou des commandes. Vous voyez chaque étape avant, et ce qui a été arrêté est proposé à la sortie. Raccourci clavier et style de couleurs par profil.
- **Tâches automatiques** : prévenir, vider le cache WSL ou proposer un profil quand la mémoire, le processeur ou le cache WSL dépasse une limite.
- **Nettoyage** : ce qui prend de la place sans servir, classé par niveau de risque (sans risque, à vérifier, avancé), avec sélection multiple, une explication par ligne, « ne plus proposer » et l'historique des gains.
- **Actions** :
  - vider le cache WSL ;
  - régler `.wslconfig` (avec sauvegarde ; les autres clés sont conservées) ;
  - arrêter ou supprimer des conteneurs, images et volumes ;
  - arrêter ou désactiver des services ;
  - tuer un processus ;
  - mode sparse, `fstrim`, compactage diskpart (avec UAC) ;
  - Corbeille côté Windows.
- **Assistant IA** (facultatif) : un bouton en bas à droite ouvre un panneau où vous parlez à un agent de code installé dans WSL (Claude Code, Codex ou Antigravity), avec votre propre abonnement et sans clé d'API. L'agent, le modèle et l'effort se choisissent dans le panneau ; la liste des modèles vient de l'agent lui-même. Il utilise les outils d'Atlas et ses propres commandes, Windows compris. Trois accès, à régler dans les Paramètres et à changer pendant une conversation : Demander, Automatique (par défaut) et Accès total. En Automatique, les actions sensibles d'Atlas (volumes Docker, doublons, arrêt de WSL, arrêt forcé d'une app) demandent toujours, sauf si vous le désactivez. Ce réglage ne couvre pas les commandes que l'agent lance lui-même, et ce qu'il lit sur le PC part chez son fournisseur.
- **Serveur MCP** (facultatif) : branchez Atlas à Claude Code ou à un autre agent de code (`Paramètres → Intégration`, commande `claude mcp add` à copier) pour une analyse rapide ou vider les caches inutilisés depuis une session de code.
- **Interface** : thème clair, sombre ou système ; 18 styles de couleurs ou le vôtre ; français et anglais ; icône dans la barre des tâches, notifications Windows, démarrage avec Windows. Tout est configurable.

## Installation

Télécharger `DevRes_<version>_x64-setup.exe` depuis les [releases](https://github.com/romainlabed/DevRes/releases). L'installation se fait sans droits administrateur, et l'app se met à jour toute seule.

L'installeur d'Atlas n'est pas signé avec un certificat de code : Windows SmartScreen affiche « Windows a protégé votre ordinateur ». Il faut cliquer sur **Informations complémentaires**, puis **Exécuter quand même**.

Prérequis : Windows 10 ou 11 avec WebView2, ce qui est le cas par défaut sur Windows 11. WSL et Docker sont facultatifs : les modules absents se masquent.

## Consommation

L'app utilise environ 250 Mo fenêtre ouverte (surtout le moteur WebView2) et **moins de 50 Mo** une fois fermée dans la barre des tâches. Dans ce mode, la fenêtre est détruite et seul le backend continue de collecter.

En arrière-plan, Atlas ne garde aucun processus ouvert dans les distributions. Un appel ponctuel est fait à chaque mesure, ce qui laisse WSL s'arrêter quand il est inactif.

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

Les données (réglages, historique SQLite) sont dans `%APPDATA%\fr.romainlabed.devres`. Le jeton du serveur MCP est dans le Gestionnaire d'identifiants Windows.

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
