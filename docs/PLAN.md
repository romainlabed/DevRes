# DevRes — plan (validé le 08/12/2026)

Tableau de bord RAM + stockage pour Windows, WSL et Docker. Open source, distribuable.

## Décisions

| Sujet | Choix |
|---|---|
| Public | Distribuable : repo public GitHub, MSI/NSIS, mises à jour auto, winget |
| Stack | Tauri 2 (Rust + React/TS), SQLite, i18n FR (défaut) + EN |
| Design | Moderne, mode sombre et mode clair (+ suivre le système) |
| Stockage | VHDX WSL, Docker, gros dossiers des distros, tous les volumes Windows avec drill-down à la demande |
| Compactage | Sparse par défaut (sans admin) ; diskpart ponctuel avec UAC |
| IA | v1, multi-fournisseurs (Claude, OpenAI, Ollama) |
| Exécution | Entièrement configurable ; défaut : barre des tâches + démarrage Windows + collecte en fond |

## Architecture

```
┌──────────────── App Tauri (Windows) ─────────────────┐
│ React : dashboard, graphiques, actions, paramètres   │
│ Rust :                                               │
│  ├ Planificateur (active/désactive chaque collecteur)│
│  ├ Collecteur RAM Windows                            │
│  ├ Collecteur volumes Windows                        │
│  ├ Scanner de dossiers (à la demande / planifié)     │
│  ├ Collecteur Docker (Docker Desktop ou dockerd WSL) │
│  ├ Pont WSL ──► devres-agent dans chaque distro      │
│  ├ Moteur d'actions (confirmations, sauvegardes)     │
│  ├ Helper élevé (même exe, --elevated, diskpart)     │
│  ├ Historique SQLite                                 │
│  └ IA : trait Provider (Claude, OpenAI, Ollama)      │
└──────────────────────────────────────────────────────┘
```

- `devres-agent` : binaire Rust statique (musl), embarqué dans l'app, copié dans chaque distro. Un processus long par distro, JSON sur stdout : `/proc/meminfo`, processus, cgroups, `df`, scans `du` à la demande.
- Détection : WSL absent/WSL1/WSL2, Docker absent/Docker Desktop/dockerd dans une distro. Un module sans cible se masque.

## Données

- RAM Windows : utilisée, standby, compressée, commit, top processus, vmmemWSL.
- RAM WSL : réel vs cache, swap, slab ; distros → services → processus groupés.
- Docker : RAM par conteneur ; images, volumes, cache de build, conteneurs arrêtés (taille, dernière utilisation).
- Volumes Windows : tous les volumes, taille, libre, système de fichiers.
- VHDX : taille sur disque Windows vs utilisé dedans (`df`) → récupérable ; sparse oui/non.
- Distros : gros dossiers + caches connus (node_modules, target, ~/.cache, npm, pip, .venv).
- Drill-down : treemap dossier par dossier, mis en cache dans SQLite.
- Inactivité : historique SQLite → liste « Candidats » RAM + disque.

## Écrans

Vue d'ensemble · RAM/WSL · Docker · Stockage · Candidats · Réglages WSL · IA · Paramètres.

## Paramètres

Mode de collecte (fond / fenêtre ouverte), modules on/off, fréquences, mode par volume (off / espace libre temps réel / scan planifié / manuel), exclusions, alertes et seuils, démarrage Windows, barre des tâches, rétention, langue, thème, IA.

## Actions (toujours confirmées)

- RAM : drop_caches, `.wslconfig` (sauvegarde, clés conservées), conteneurs/compose, services, kill processus, `wsl -t`.
- Stockage : sparse (`wsl --manage <d> --set-sparse true`), `fstrim -av`, compactage diskpart (shutdown + UAC + gain mesuré), prune Docker un par un, Corbeille côté Windows, nettoyeurs connus côté distro (pas de `rm` libre en v1).

## IA

Trait `Provider`, instantané masqué → recommandations JSON. Claude : HTTP direct, `claude-opus-5-5`, thinking adaptatif, effort bas, `fallbacks: "default"` + beta `server-side-fallback-2026-07-01`, gestion de `stop_reason: "refusal"`. OpenAI, Ollama (local, sans clé). Clés dans le Gestionnaire d'identifiants Windows. Aperçu de l'envoi. Jamais d'action automatique.

## Distribution

Repo public (MIT), CI GitHub Actions Windows, `tauri-plugin-updater` signé, manifeste winget, avertissement SmartScreen documenté.

## Phases

| # | Contenu |
|---|---|
| 0 | Squelette, CI, i18n, thème clair/sombre, Paramètres, planificateur |
| 1 | RAM Windows, devres-agent, vue d'ensemble live |
| 2 | Docker, cache vs réel, treemap RAM |
| 3 | Stockage : volumes, VHDX vs df, scanner + treemap disque |
| 4 | Historique SQLite, inactivité, Candidats |
| 5 | Actions RAM + `.wslconfig` |
| 6 | Actions stockage |
| 7 | IA multi-fournisseurs |
| 8 | Tray, alertes, démarrage auto, modes de collecte |
| 9 | Installeur, updater, winget |

## À vérifier sur la machine

- Clés `.wslconfig` pour autoMemoryReclaim/sparseVhd sur WSL 3.0.5.
- Emplacement du VHDX Docker Desktop selon la version.
- Santé disque lisible sans admin.
