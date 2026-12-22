---
name: readme-demo
description: Refaire l'animation (motion design) en haut du README de DevRes, docs/media/tour.webp. À utiliser pour « refaire la démo », « mettre à jour le GIF / la vidéo du README », « enregistrer une visite de l'interface », ou après un changement visuel important.
---

# Animation du README (docs/media/tour.webp)

Visite guidée enregistrée dans la vraie app (build debug, données isolées) via le screencast CDP de WebView2, avec un faux curseur animé, puis assemblée en WebP animé. GitHub affiche le WebP animé dans `<img>`. Le dépôt est **public** : rien de personnel ne doit apparaître.

## Étapes

1. Build debug : `cd app; npx tauri build --debug --no-bundle` (arrêter avant la seule instance de `E:\ProjectDev`, jamais l'app installée).
2. Table d'anonymisation **locale** `%TEMP%\devres-demo\map.js` (jamais commitée, jamais recopiée dans le dépôt ni dans un skill) :
   `window.__DEMO_MAP = [["regex", "remplacement"], ...];` (appliquée avec `gi` à chaque chaîne reçue du backend). Y mettre le nom d'utilisateur Windows/Linux, les noms de projets, conteneurs, volumes et dossiers privés. Ordre : chaînes longues d'abord (`ProjectDev/…/Projet` avant `ProjectDev`, `romain` avant `romai`).
3. `powershell.exe -NoProfile -ExecutionPolicy Bypass -File E:\ProjectDev\DevRes\scripts\demo\run.ps1` : lance l'instance de test (port 9223), exécute `scripts/demo/record.mjs`, écrit les images dans `%TEMP%\devres-demo\frames`. La dernière ligne doit être `leaks: 0`.
4. Assemblage (Pillow, par ex. venv dans le scratchpad) :
   `python scripts/demo/build.py 2.5 12 1200 62 docs/media/tour.webp /mnt/c/Users/<user>/AppData/Local/Temp/devres-demo` → ~48 s, ~5,4 Mo (l'enregistrement dure ~120 s, 5 min en tout avec l'analyse du disque).
   Captures fixes du README : `%TEMP%\devres-demo\stills\*.png`, converties en `docs/media/{cpu,gpu,memory,cleanup,profiles,styles}.webp` (Pillow, `quality=82`). Relire les `.txt` à côté : c'est tout le texte visible, pour repérer un nom privé.
5. Vérifier une planche d'images extraites du WebP (thème sombre dès la 1re image, carte des fichiers chargée, aucun nom privé), puis relire `strings` si besoin.

## Fonctionnement

- `app/src/api.ts` appelle `window.__devresDemo` (s'il existe) sur chaque réponse `call()` et chaque événement. Seul `scripts/demo/inject.js` le définit (injecté par `Page.addScriptToEvaluateOnNewDocument`). Les objets internes de Tauri (`__TAURI_INTERNALS__`) sont non modifiables : on ne peut pas intercepter plus bas.
- Les arbres de la carte des fichiers (`name`, `size`, `path`, `children`/`dir`) ont tous leurs noms remplacés par des noms génériques déterministes (extension gardée), racine et « … » conservés.
- Pour retrouver ce qui fuit : `inject.js` garde `window.__strs` (entrées) et `window.__out` (sorties) ; les relire via CDP après avoir visité chaque page.

## Pièges

- `record.mjs` écrit des réglages de démo dans l'instance isolée (style Lave, trois profils). Les profils ne visent que des programmes inventés (`navigateur-demo`…) : les activer ne fait rien. Ne jamais y mettre un vrai programme.
- Fenêtre de 1480 × 925 : plus étroit, les titres des tuiles sont coupés.
- Style voulu pour les visuels : Lave (celui du logo), thème sombre, thème clair seulement à la fin.
- Le parcours ne clique jamais sur une action réelle (pas de « Libérer », « Nettoyer », « Enregistrer », pas de confirmation) : seulement navigation, survols, cases à cocher, « Auto », curseur, menu.
- Le clic final sur le bouton de thème est enregistré dans les réglages de l'instance de test : `record.mjs` remet le sombre au début si besoin.
- Recherche de processus : choisir un mot qui existe (« edge »), sinon la liste est vide.
- Attendre `.fmap .chip` après le clic sur un volume analysé, sinon l'explorateur filme un écran vide.
