---
name: verifier-ui
description: Vérifier visuellement l'interface DevRes (captures de toutes les pages en clair et sombre, ou parcours interactif). À utiliser pour « vérifier l'UI », « faire des captures », « screenshot », « voir si le design est cassé », après une modif du front.
---

# Vérifier l'UI de DevRes par captures

L'app est une WebView2 : on l'ouvre avec un port de debug et un script Node pilote la page par le protocole CDP.

## Étapes

1. Construire l'app de debug (skill `build-test`, étape 4).
2. Captures de toutes les pages, clair + sombre :
   `powershell.exe -NoProfile -ExecutionPolicy Bypass -File 'E:\ProjectDev\DevRes\scripts\dev-shots.ps1'`
   - Données isolées dans `%TEMP%\devres-test` (`settings.json` créé avec autostart et alertes coupés) via `DEVRES_DATA_DIR`.
   - Si DevRes est installé et ouvert, l'instance de test tourne quand même : avec `DEVRES_DATA_DIR`, l'app saute le verrou d'instance unique, et `WEBVIEW2_USER_DATA_FOLDER` (dans `dev-shots.ps1`) lui donne son propre processus WebView2. Sans ce dossier, la WebView rejoint celle de l'app installée et le port de debug ne répond pas. Ne jamais fermer l'app installée de l'utilisateur.
   - Port `9223` via `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9223`.
   - Options : `SHOTS_ONLY` (index des pages dans la barre latérale, ex. `0` = Vue d'ensemble), `SHOTS_SCROLL=1` (capture aussi le bas des pages longues, suffixe `-bottom`) ou `SHOTS_SCROLL=<sélecteur CSS>` (fait défiler jusqu'au dernier élément qui correspond, ex. `.section-title`), `SHOTS_TABS=<sélecteur CSS>` (sur chaque page capturée, clique chaque onglet interne et capture, suffixe `-<n>-<libellé>` ; ex. `SHOTS_ONLY=9 SHOTS_TABS='.settings-nav .nav'` pour toutes les sections de Paramètres), `SHOTS_THEMES`, `SHOTS_WAIT`, `SHOTS_BOOT` (secondes avant capture, 12 par défaut).
   - PNG dans `%TEMP%\devres-shots`, lisibles depuis WSL dans `/mnt/c/Users/romai/AppData/Local/Temp/devres-shots/`.
3. Lire chaque PNG et chercher : débordements horizontaux, lignes qui passent à la ligne, jauges absentes, textes non traduits, contraste du mode clair.
4. Parcours interactif (clic, scroll, modale) : même principe, un `.mjs` qui fait `Runtime.evaluate` (ex. `document.querySelectorAll('.sidebar .nav')[i].click()`, `document.querySelector('.main').scrollTo(0, y)`) puis `Page.captureScreenshot`. Ne jamais cliquer « Confirmer » dans une modale : les actions sont réelles (suppression Docker, kill…).
   Clic sur un graphique (instant passé) : `mouseMoved`, puis `mousePressed` et `mouseReleased` au même point. Texte dans un champ : clic, puis `Input.insertText`.
   Priorités et profils : tester avec un programme jetable (`ping.exe` pour la priorité, une petite fenêtre compilée avec `csc.exe` pour la fermeture et la relance), jamais avec les apps ouvertes de l'utilisateur. Ne pas lancer une étape « Arrêter WSL » : la session de l'agent tourne souvent dedans. `profile_plan` suffit pour vérifier.
   Fenêtre de test cachée derrière une autre : DevRes passe au rythme d'arrière-plan (30 s). Ajouter `--disable-features=CalculateNativeWinOcclusion` à `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS`. Après un test de priorité tué de force, relancer l'app avec les mêmes données pour remettre les priorités d'origine.
   Choix d'interface voulus : visuel d'abord (graphiques, carte, logos), toujours choisir une app dans une liste avec logo et recherche (`AppPicker`), jamais taper un nom de processus.
5. Glisser à la souris (ex. zoom du graphique mémoire) : `Input.dispatchMouseEvent` avec `mousePressed`, plusieurs `mouseMoved` (`buttons: 1`) puis `mouseReleased`, aux coordonnées lues par `getBoundingClientRect()` de `.recharts-surface`. Lancer l'app à la main (variables de `dev-shots.ps1`, `Start-Process`, `Start-Sleep 12`), puis `node` sur le script : un `.mjs` du scratchpad WSL se lance depuis PowerShell via son chemin `\\wsl.localhost\Ubuntu\...`.
6. Depuis un worktree, lancer le `dev-shots.ps1` **du worktree** (il prend l'exe de debug à côté de lui) et toujours avec `-ExecutionPolicy Bypass`.

## Panneau IA (bouton flottant en bas à droite)

- Ouvrir : `document.querySelector('.ai-fab').click()` ; onglets : `.ai-bar .seg button` ; fermer sans clic : retirer la classe `open` de `.ai-panel`.
- Ne pas cliquer sur une suggestion (`.ai-prompt`) ni envoyer de message : l'app de test partage le Gestionnaire d'identifiants avec l'app installée, donc l'appel part vraiment vers l'API avec la clé de l'utilisateur (coût). `window.__TAURI_INTERNALS__.invoke` n'est pas remplaçable (propriété non writable) : impossible de simuler `ai_chat` par CDP.
- Si une vraie réponse est nécessaire, demander d'abord à l'utilisateur ; garder le profil de test en « Tout demander » pour que rien ne s'exécute.

## Depuis un worktree

- `git.exe` obligatoire dans `E:\ProjectDev\DevRes.worktrees\<slug>` (le `.git` pointe vers un chemin `E:/`, `git` de WSL échoue).
- `npm ci` dans `app/` du worktree avant `tsc` ou le build.
- Le script de captures marche depuis le worktree (chemins relatifs) : `powershell.exe -NoProfile -ExecutionPolicy Bypass -Command "& 'E:\ProjectDev\DevRes.worktrees\<slug>\scripts\dev-shots.ps1'"` (sans `-ExecutionPolicy Bypass`, PowerShell refuse le script).
- Page Programmes : `SHOTS_WAIT=15000` (le calcul de la liste prend quelques secondes).

## Tester une désinstallation de bout en bout (page Programmes)

Jamais sur un vrai logiciel. On crée un faux programme dans HKCU, dont le « désinstalleur » supprime sa propre clé :
```powershell
$k='HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\DevResTestDummy'
$loc="$env:TEMP\devres-dummy"; New-Item -ItemType Directory -Force $loc | Out-Null; Set-Content "$loc\dummy.txt" ('x'*50000)
New-Item -Force $k | Out-Null
Set-ItemProperty $k DisplayName 'DevRes Test Dummy'; Set-ItemProperty $k InstallLocation $loc
Set-ItemProperty $k UninstallString 'cmd.exe /c rmdir /s /q "%TEMP%\devres-dummy" & reg delete "HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\DevResTestDummy" /f'
```
Pour tester les restes proposés à la Corbeille, retirer le `rmdir` et créer aussi `%LOCALAPPDATA%\DevRes Test Dummy`.
Puis lancer l'app de debug (port 9223, données isolées) et `node references/uninstall-dummy.mjs <outDir>` : le script filtre sur « DevRes Test Dummy », s'arrête si la liste ne contient pas exactement ce programme, et c'est le seul cas où cliquer « Confirmer » est permis. Vérifier ensuite : clé absente (`Test-Path $k` → False), ligne `program` dans la table `cleanups` de `%TEMP%\devres-test\devres.db` avec le gain mesuré.
winget : seulement « Vérifier » (lecture), jamais « Mettre à jour » pendant un test.

## Règles de design voulues par l'utilisateur

Moderne et soigné, mode clair et sombre (thème Système par défaut). Toute nouvelle interface reprend la DA existante : jetons de `styles.css` (`--accent-grad`, `--surface-*`, `.card`, `.btn`, `.badge`, `.seg`, `.setting`), icônes lucide, textes FR traduits dans `i18n.ts`. Paramètres : menu de sections à gauche (`.settings-nav`, boutons `.nav`), une section à la fois à droite (titre + phrase, puis cartes de lignes `.setting`) ; l'onglet ouvert vit dans `location.hash` (`#ai` depuis le panneau IA). Pas de widget natif : listes déroulantes = `PillMenu` (`field` pour un champ de formulaire, options `group` pour des sous-titres), réglages numériques = `RangeField` (curseur comme Réglages WSL, puce « Par défaut » qui remet la valeur par défaut, affichée en grisé quand on y est), `NumberField` seulement pour une valeur à taper (port MCP) ; jamais de `<select>` ni de `type="number"` (roulette native). Couleurs de séries validées avec le skill `dataviz` (`--s1..--s3`) ; la treemap utilise une seule teinte (la surface encode la taille). Exception voulue par l'utilisateur : la carte « Répartition de la taille » de la page Programmes donne une couleur différente à chaque programme : la couleur dominante de son logo (commande `program_icons`, `icons.rs`), sinon une teinte `HUES` stable tirée du nom (`tint()` dans `Programs.tsx`). Logos aussi dans la liste « Tous les programmes ». Pas de carré blanc derrière les logos de la carte (refusé : « moche ») ; nom sous le logo quand il ne tient pas à côté. Dans les tuiles du haut, actions en boutons avec libellé (« Désinstaller », « Mettre à jour »), pas en petites icônes : l'utilisateur les trouvait difficiles à utiliser. Les logos arrivent après la liste : attendre ~20 s (`SHOTS_WAIT`) avant de capturer. Il a refusé le gris uni et les couleurs par catégorie d'usage (« moche »).

## Lancer l'app en local pour l'utilisateur (« lance-moi l'app »)

Après le build de debug, on la lance à côté de la version installée, sans fermer celle-ci :
`powershell.exe -NoProfile -Command "$env:DEVRES_DATA_DIR=\"$env:TEMP\devres-test\"; $env:WEBVIEW2_USER_DATA_FOLDER=\"$env:TEMP\devres-test\webview\"; Start-Process 'E:\ProjectDev\DevRes\app\src-tauri\target\debug\devres.exe'"`
(dans un appel depuis WSL, échapper les `$` en `\$`). La fenêtre de debug affiche « DevRes 0.x.y » comme l'autre ; l'utilisateur la ferme lui-même.
