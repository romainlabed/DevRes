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
| IA | Agents de code installés dans WSL (Claude Code, Codex, Antigravity), sans clé d'API |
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
│  └ IA : agents de code lancés dans WSL (agents.rs)   │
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

Vue d'ensemble · RAM/WSL · Processeur · Docker · Stockage · Programmes · Candidats · Profils · Réglages WSL · Paramètres. L'assistant IA est un panneau latéral ouvert par un bouton flottant (bas droite), présent sur toutes les pages.

## Programmes installés (`programs.rs`)

- Sources : clés `Uninstall` du registre (HKLM 64/32 bits, HKCU) et paquets du Store (`PackageManager`).
- Taille : `EstimatedSize`, puis taille réelle du dossier mesurée en arrière-plan à la première visite (enregistrée au fur et à mesure).
- Dernière utilisation : exécutables vus par DevRes (table `exe_seen`, gardée 400 jours), UserAssist (menu Démarrer, Explorateur), Prefetch en option (lu avec UAC).
- Dépendances : `*.runtimeconfig.json` contre les runtimes .NET installés (même majeure, mineure ≥), dépendances des paquets Store, `ParentKeyName`, runtimes partagés connus, liens WSL/Docker/Rust MSVC.
- Niveaux : critique (bloqué sauf réglage), risqué (case « j'ai lu les avertissements »), attention. Vérifiés à nouveau côté Rust avant de désinstaller.
- Désinstallation : désinstalleur de l'éditeur (interactif par défaut, UAC si machine), `msiexec /x`, `RemovePackageAsync` pour le Store ; vérification que l'entrée a disparu, gain mesuré, restes proposés à la Corbeille. Jamais depuis l'IA ni le MCP.

## Historique des processus et processeur

- `proc_samples` : les 25 plus gros programmes (Windows, WSL, Docker) et les 10 plus actifs, toutes les 10 s (réglable de 5 à 60 s), gardés 7 jours (environ 2,4 Ko par relevé : 145 Mo au plus, 50 Mo en arrière-plan). Les petits programmes sont additionnés, avec le cache WSL et la charge de chaque cœur : la carte mémoire et les graphiques d'un instant passé sont donc complets. Fenêtre fermée, le rythme suit la collecte en arrière-plan : relever plus souvent réveillerait chaque distro. Un clic sur un graphique appelle `processes_at` (relevé le plus proche).
- CPU (`cpu.rs`) : total et par cœur avec sysinfo ; WSL et Docker calculés entre deux relevés de leur temps cumulé ; VM WSL et processus protégés (noyau, antivirus, services, interruptions) par PDH, car Windows refuse de les ouvrir.
- Température : zone thermique ACPI par PDH, sans droits administrateur. Les capteurs de chaque cœur demanderaient un pilote noyau : refusé. Absente sur certains PC.
- CPU des processus : temps cumulé entre deux lectures (`cpu_since`), car sysinfo annonce 0 % aux deux premières lectures d'un nouveau processus. RAM des processus protégés : plage de travail privée, par PDH.
- Mémoire : RAM d'un programme = plage de travail privée (comme le Gestionnaire des tâches), par PDH. Le partagé compterait une fois par programme et le total dépasserait la RAM : il est montré à part, comme reste (utilisée − programmes − noyau), avec le noyau (`WinMem.kernel`). Historique par programme : `mem_history`, échantillons joints aux listes de processus.
- Vue d'ensemble : quatre grands pourcentages sur leur graphique (processeur, mémoire, carte graphique, stockage), réseau et disques en direct (`Pdh::io`, non enregistrés), activité du PC (`activity.tsx`), programmes les plus gourmands sur les trois ressources, nettoyage. Le profil se change depuis la barre de titre (`ProfileMenu`), avec le même aperçu que la page Profils.
- Carte graphique (`gpu.rs`, page `Gpu.tsx`) : charge, mémoire et programmes par PDH (`GPU Engine`, `GPU Process Memory`) ; charge = moteur le plus occupé, comme le Gestionnaire des tâches. Température et ventilateur par D3DKMT, watts et fréquence par NVML (NVIDIA seulement, fenêtre visible seulement, session fermée ensuite pour laisser la carte s'éteindre). Mémoire de `dwm` plafonnée : Windows y recompte les fenêtres des autres. Historique 7 jours dans `gpu_samples`. Composants communs avec la page Processeur : `usage.tsx`.
- « Tout le reste » : bande du bas du graphique, détaillée au clic. Un programme en sort à chaque mesure où il atteint `cpu.chart_pct` (2 % par défaut), puis y retourne. Carte du processeur : `FileMap` avec `fmt`. Grille des cœurs : `coreCols` remplit toutes les lignes.
- Page Processeur : graphique empilé des 8 programmes les plus actifs (`cpu_history`, une liste par point), mode « Direct » sur 3 min gardé côté interface (`cpuTrail`), un mini-graphique par cœur et par programme.
- Choix d'une app (`apps.rs`, `applist.tsx`) : menu Démarrer lu par `shell:AppsFolder` (nom, logo, programme) et processus en cours. On ne tape jamais un nom de processus.
- App signalée : sans fenêtre, ni lancée depuis une app qui en a une, au-dessus de 5 % en moyenne pendant 10 min.
- Priorités (`priority.rs`) : voir `docs/cpu-priority.md`.

## Profils (`profiles.rs`)

- Un profil ferme des apps (`WM_CLOSE`, jamais de force), arrête ou met en pause des conteneurs, arrête WSL, vide le cache, règle les priorités, lance des apps et des commandes.
- Style propre (`style`, facultatif) : couleurs et fond de l'app tant que le profil est actif ; en le quittant, l'app reprend le sien.
- `plan` donne les étapes (`do`, `ask`, `skip`) et `run` exécute celles gardées, par clé : l'interface n'envoie jamais d'action. WSL inactif = aucun terminal, VS Code ou Claude Code ouvert, et pas d'activité depuis X min ; sinon `ask`.
- Ce qui a été arrêté est enregistré après chaque étape (`scans`, clé `profile:state`) et proposé à la sortie.
- Barre des tâches et raccourci global : aperçu dans la fenêtre, ou exécution directe si « Activer sans demander » (les étapes `ask` sont alors laissées telles quelles).
- IA : `propose_profile` crée un brouillon limité aux apps en cours, sans programme à lancer ni commande. `propose_switch` ouvre seulement l'aperçu d'un profil existant. Ni l'IA ni le MCP n'activent un profil.

## Paramètres

Mode de collecte (fond / fenêtre ouverte), modules on/off, fréquences, mode par volume (off / espace libre temps réel / scan planifié / manuel), exclusions, alertes et seuils, démarrage Windows, barre des tâches, rétention, langue, thème, IA.

## Actions (toujours confirmées)

- RAM : drop_caches, `.wslconfig` (sauvegarde, clés conservées), conteneurs/compose, services, kill processus, `wsl -t`.
- Stockage : sparse (`wsl --manage <d> --set-sparse true`), `fstrim -av`, compactage diskpart (shutdown + UAC + gain mesuré), prune Docker un par un, Corbeille côté Windows, nettoyeurs connus côté distro (pas de `rm` libre en v1).

## IA

L'assistant est un agent de code installé dans WSL, lancé par Atlas avec l'abonnement de l'utilisateur. Aucune clé d'API : celles des anciennes versions sont effacées du Gestionnaire d'identifiants au démarrage.

- `agents.rs` : les trois protocoles en JSON par lignes. Claude Code : `claude -p` en stream-json ; Codex : `codex app-server` ; Antigravity : `agy acp`.
- `ai.rs` : une seule conversation, gardée côté Rust (le panneau peut se fermer), dossier de travail `~/.atlas/assistant`, processus fermé après 5 min sans activité et à la fermeture d'Atlas. Modèles, efforts et limites viennent de l'agent lui-même.
- Outils d'Atlas : serveur MCP réservé à l'assistant (port libre et jeton tirés à chaque lancement, écrits dans `assistant-mcp.json`), joint par `devres.exe --mcp-stdio <fichier>` lancé depuis WSL. Pas besoin du mode réseau `mirrored`.
- Registre commun (`tools.rs`) pour le panneau et le MCP. Outils de lecture (`tools::read`) : `overview` (tout le PC : processeur, cartes graphiques, disques, réseau, priorités, profils, tâches), `list_cleanups`, `list_processes` (tri RAM, processeur ou carte graphique), `history` (moyenne, pic et programmes responsables, 7 jours), `find_dev_caches` (WSL + caches Windows npm/pip/yarn/go/gradle/maven/nuget/cargo, seuil d'inactivité), `find_duplicates` (taille → 64 Ko → contenu ; AppData, dossiers cachés et node_modules exclus ; la copie la plus ancienne est gardée).
- `execute_actions` cite des **ids d'offres** trouvées par Atlas, jamais un chemin ni une commande. L'agent a aussi ses propres commandes (WSL et PowerShell).
- Accès, valeur de départ dans les Paramètres, modifiable dans le panneau :

| Accès | Actions d'Atlas | Claude Code | Codex | Antigravity |
|---|---|---|---|---|
| Demander | toutes confirmées | `manual` | `danger-full-access` + `untrusted` | `default` |
| Automatique (défaut) | sensibles confirmées | `auto` | `workspace-write` + `on-request` + `auto_review` | `auto` |
| Accès total | aucune confirmation | `bypassPermissions` | `danger-full-access` + `never` | `default`, Atlas répond oui à tout |

- Actions sensibles : `force_kill` (arrêt forcé d'une app Windows), `wsl_stop` (compactage/sparse), `docker_volume`, `duplicates`. Chacune a un interrupteur « toujours demander », activé par défaut. Il ne couvre que les actions d'Atlas, pas les commandes de l'agent.
- Plus de masquage : l'agent lit le PC lui-même, masquer les seuls outils d'Atlas ne garantissait rien.
- Fichiers Windows → Corbeille ; caches de distro → suppression (ils se reconstruisent).
- Journal : table `cleanups` avec la source (app, ai, mcp, auto) et le gain mesuré quand l'action le donne.

## Tâches automatiques (`rules.rs`)

- « Quand RAM / processeur / cache WSL dépasse X pendant N min » → prévenir, vider le cache WSL ou proposer un profil. Aucune par défaut, sans appel à l'IA.
- Une tâche s'exécute une fois, puis attend le retour sous le seuil et 30 min. Un profil n'est activé sans clic que s'il est réglé sur « Activer sans demander ».
- L'IA en prépare une avec `propose_rule` ; seul l'utilisateur l'enregistre.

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
| 7 | IA : panneau latéral, outils, accès et serveur MCP ; puis agents de code de WSL à la place des clés d'API |
| 8 | Tray, alertes, démarrage auto, modes de collecte |
| 9 | Installeur, updater, winget |

## À vérifier sur la machine

- Clés `.wslconfig` pour autoMemoryReclaim/sparseVhd sur WSL 3.0.5.
- Emplacement du VHDX Docker Desktop selon la version.
- Santé disque lisible sans admin.
