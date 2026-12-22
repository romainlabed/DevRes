---
name: ui-conventions
description: Conventions visuelles voulues par l'utilisateur dans DevRes (couleurs des jauges et graphiques, seuils vert/orange/rouge, tuiles, graphiques par programme). À utiliser avant de créer ou modifier une page, une jauge, un graphique, une tuile ou une liste d'apps.
---

# Conventions d'interface DevRes

- **Couleurs d'un pourcentage d'utilisation** (processeur, RAM, carte graphique, mémoire vidéo, disques) : vert sous 50 %, orange à partir de 50 %, rouge à partir de 80 %. Partout pareil, jauges, barres et graphiques, sans exception par ressource.
- **Température** : échelle 0 à 120 °C, orange à partir de 70, rouge à partir de 90.
- **Tuiles** : le graphique est en fond, derrière le texte, transparent, sur toute la tuile (`Stat` prop `back`). Jamais de jauge ronde par-dessus un graphique : juste le pourcentage en grand.
- **Même style pour toutes les tuiles** (`Stat` et `Dial`) : icône sur pastille, teinte de la carte (`tone`), courbe estompée. L'action principale (`hero`) a le même style en violet léger, jamais un aplat violet-cyan.
- **Couleurs des parties du PC** sur un même graphique : `--c-cpu`, `--c-ram`, `--c-gpu` (violet, cyan, rose par défaut).
- **Couleur de l'app au choix de l'utilisateur** (Paramètres > Apparence, `accent.ts`) : jamais de couleur de marque en dur. Utiliser `--accent`, `--accent-2`, `--accent-grad`, `--accent-soft`, `--accent-text`, `--tile` (tuile sans niveau), `--s1` à `--s5` (séries), `HUES` (programmes) ; ombres et halos avec `rgb(from var(--a1) r g b / .6)`. Seuls vert/orange/rouge de niveau (`--good`, `--warn`, `--bad`) sont fixes.
- **Styles** (`STYLES` dans `accent.ts`, groupes de 6) : deux couleurs + un fond (`neutral`, `tint`, `contrast`), choisis sur un aperçu miniature de l'app (`StylePreview`, mêmes variables CSS), jamais une simple pastille. L'utilisateur aime les rouges vifs. Fonds et textes : `--bg`, `--surface*`, `--text*`, jamais une couleur en dur, sinon le fond teinté ne suit pas. Une tuile sans niveau évite le rouge (réservé à 80 % et plus) : elle passe au framboise.
- **Nom affiché** : « Atlas » (provisoire, choisi le 2026-12-22) dans tout texte visible, avec l'élision (« d'Atlas », « qu'Atlas »). Garder `DevRes`/`devres` dans ce qui ne se voit pas : `SERVICE` dans `ai.rs` (clés d'IA enregistrées sous ce nom), `identifier` et `productName` de `tauri.conf.json` (données, mise à jour), dépôt GitHub, winget, serveur MCP `devres`, `devres.exe`.
- **Logo** : barres blanches sur dégradé rouge-orangé `#ff3d1f` → `#ffb020` (style Lave), partout et toujours, même quand le style de l'app change. Source `app/icon.svg` ; régénérer avec `npx tauri icon icon.svg -o <dossier temporaire>` puis ne recopier que les fichiers déjà présents dans `src-tauri/icons`.
- **Profils** : chacun a son style (`Profile.style`, défaut selon l'icône), appliqué à toute l'app tant qu'il est actif. Un bloc qui appartient à un profil s'affiche dans ses couleurs avec `styled(p.style, "classes")`.
- **Texte lisible avant tout** : jamais une courbe nette sous un petit texte. Le graphique s'estompe sous le texte (masque) ou le texte est sur une bande sans courbe ; informations secondaires en gras (600+), 13 px minimum, couleur `--text`. Modèle : `Dial` dans `Overview.tsx`.
- **Une carte = un seul bloc** : la bande du bas garde la couleur et le dégradé du haut, séparée par une fine ligne teintée, jamais un fond neutre.
- **Graphique par programme** : « Tout le reste » toujours en bas de la pile et cliquable ; un programme a sa bande dès qu'il atteint le seuil à cet instant ; infobulle du plus gros au plus petit, « Tout le reste » en dernier.
- **Choix d'une app** : liste avec logo et recherche, jamais un nom de processus à taper.
- **Visuel d'abord** : graphiques, cartes, logos. Pas de barre vide ni de tiret quand une valeur manque ; pas d'élément seul sur la dernière ligne d'une grille.
