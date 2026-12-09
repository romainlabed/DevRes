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

Vue d'ensemble · RAM/WSL · Docker · Stockage · Programmes · Candidats · Réglages WSL · Paramètres. L'assistant IA est un panneau latéral ouvert par un bouton flottant (bas droite), présent sur toutes les pages.

## Programmes installés (`programs.rs`)

- Sources : clés `Uninstall` du registre (HKLM 64/32 bits, HKCU) et paquets du Store (`PackageManager`).
- Taille : `EstimatedSize`, puis taille réelle du dossier mesurée en arrière-plan à la première visite (enregistrée au fur et à mesure).
- Dernière utilisation : exécutables vus par DevRes (table `exe_seen`, gardée 400 jours), UserAssist (menu Démarrer, Explorateur), Prefetch en option (lu avec UAC).
- Dépendances : `*.runtimeconfig.json` contre les runtimes .NET installés (même majeure, mineure ≥), dépendances des paquets Store, `ParentKeyName`, runtimes partagés connus, liens WSL/Docker/Rust MSVC.
- Niveaux : critique (bloqué sauf réglage), risqué (case « j'ai lu les avertissements »), attention. Vérifiés à nouveau côté Rust avant de désinstaller.
- Désinstallation : désinstalleur de l'éditeur (interactif par défaut, UAC si machine), `msiexec /x`, `RemovePackageAsync` pour le Store ; vérification que l'entrée a disparu, gain mesuré, restes proposés à la Corbeille. Jamais depuis l'IA ni le MCP.

## Paramètres

Mode de collecte (fond / fenêtre ouverte), modules on/off, fréquences, mode par volume (off / espace libre temps réel / scan planifié / manuel), exclusions, alertes et seuils, démarrage Windows, barre des tâches, rétention, langue, thème, IA.

## Actions (toujours confirmées)

- RAM : drop_caches, `.wslconfig` (sauvegarde, clés conservées), conteneurs/compose, services, kill processus, `wsl -t`.
- Stockage : sparse (`wsl --manage <d> --set-sparse true`), `fstrim -av`, compactage diskpart (shutdown + UAC + gain mesuré), prune Docker un par un, Corbeille côté Windows, nettoyeurs connus côté distro (pas de `rm` libre en v1).

## IA

Agent avec outils (`ai.rs`), Claude / OpenAI / Ollama, HTTP direct, clés dans le Gestionnaire d'identifiants Windows, masquage strict par défaut (pas de chemin Windows complet envoyé).

- Registre commun (`tools.rs`) pour le panneau et le MCP. Outils de lecture : `overview`, `list_cleanups`, `find_dev_caches` (WSL + caches Windows npm/pip/yarn/go/gradle/maven/nuget/cargo, seuil d'inactivité), `find_duplicates` (taille → 64 Ko → contenu ; AppData, dossiers cachés et node_modules exclus ; la copie la plus ancienne est gardée).
- L'IA ne lance rien elle-même : `propose_plan` cite des **ids d'offres** trouvées par DevRes (jamais un chemin ni une commande). Le panneau exécute selon les droits.
- Niveaux d'action : sûr (se recrée), à vérifier (arrêt/suppression), sensible (`wsl_stop` compactage/sparse, `docker_volume`, `duplicates`).
- Droits : Tout demander / Sûr en auto / Tout en auto. Chaque catégorie sensible a un interrupteur « toujours demander » (activé par défaut, avertissement de perte de données à la désactivation).
- Fichiers Windows → Corbeille ; caches de distro → suppression (ils se reconstruisent).
- Journal : table `cleanups` avec la source (app, ai, mcp) et le gain mesuré quand l'action le donne.
- Consommation : table `ai_usage` (tokens entrée/sortie de chaque appel, par fournisseur et modèle, enregistrés dès l'appel payé, même si le tour échoue ensuite ; non purgée par la rétention). Coût estimé côté front avec les tarifs du catalogue de modèles ; le solde de crédits n'est pas accessible avec une clé API standard.
- Claude : historique en ajout seul (blocs thinking renvoyés tels quels), tous les `tool_result` dans un seul message, `fallbacks: "default"` sur les modèles qui l'acceptent, gestion de `refusal`.

## MCP

Serveur Streamable HTTP dans l'app (`mcp.rs`), `127.0.0.1:<port>` (28417 par défaut, sous la plage éphémère Linux que le mode mirrored réserve aussi côté Windows), jeton Bearer dans le Gestionnaire d'identifiants, contrôle Host/Origin. Joignable depuis WSL en `networkingMode=mirrored`. Mêmes outils de lecture + `execute_actions` (désactivable). Le client valide ses appels ; les actions sensibles passent par l'élicitation MCP (refusées si le client ne la gère pas) ; l'arrêt / compactage de WSL est refusé via MCP.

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
| 7 | IA multi-fournisseurs, puis agent avec outils, panneau latéral, droits et serveur MCP |
| 8 | Tray, alertes, démarrage auto, modes de collecte |
| 9 | Installeur, updater, winget |

## À vérifier sur la machine

- Clés `.wslconfig` pour autoMemoryReclaim/sparseVhd sur WSL 3.0.5.
- Emplacement du VHDX Docker Desktop selon la version.
- Santé disque lisible sans admin.
