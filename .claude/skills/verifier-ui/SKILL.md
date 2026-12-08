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
   - Options : `SHOTS_ONLY` (index des pages dans la barre latérale, ex. `0` = Vue d'ensemble), `SHOTS_SCROLL=1` (capture aussi le bas des pages longues, suffixe `-bottom`) ou `SHOTS_SCROLL=<sélecteur CSS>` (fait défiler jusqu'au dernier élément qui correspond, ex. `.section-title`), `SHOTS_THEMES`, `SHOTS_WAIT`, `SHOTS_BOOT` (secondes avant capture, 12 par défaut).
   - PNG dans `%TEMP%\devres-shots`, lisibles depuis WSL dans `/mnt/c/Users/romai/AppData/Local/Temp/devres-shots/`.
3. Lire chaque PNG et chercher : débordements horizontaux, lignes qui passent à la ligne, jauges absentes, textes non traduits, contraste du mode clair.
4. Parcours interactif (clic, scroll, modale) : même principe, un `.mjs` qui fait `Runtime.evaluate` (ex. `document.querySelectorAll('.sidebar .nav')[i].click()`, `document.querySelector('.main').scrollTo(0, y)`) puis `Page.captureScreenshot`. Ne jamais cliquer « Confirmer » dans une modale : les actions sont réelles (suppression Docker, kill…).

## Règles de design voulues par l'utilisateur

Moderne et soigné, mode clair et sombre (thème Système par défaut). Couleurs de séries validées avec le skill `dataviz` (`--s1..--s3`) ; la treemap utilise une seule teinte (la surface encode la taille).

## Lancer l'app en local pour l'utilisateur (« lance-moi l'app »)

Après le build de debug, on la lance à côté de la version installée, sans fermer celle-ci :
`powershell.exe -NoProfile -Command "$env:DEVRES_DATA_DIR=\"$env:TEMP\devres-test\"; $env:WEBVIEW2_USER_DATA_FOLDER=\"$env:TEMP\devres-test\webview\"; Start-Process 'E:\ProjectDev\DevRes\app\src-tauri\target\debug\devres.exe'"`
(dans un appel depuis WSL, échapper les `$` en `\$`). La fenêtre de debug affiche « DevRes 0.x.y » comme l'autre ; l'utilisateur la ferme lui-même.
