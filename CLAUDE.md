# DevRes

App Windows Tauri 2 (Rust `app/src-tauri`, React/TS `app/src`) + agent Linux `agent/` (Rust, musl) qui tourne dans chaque distro WSL. Plan : `docs/PLAN.md`. Documentation technique : lidspace « DevRes » (MCP `lidboard-projet-dev`).

## Capitalisation automatique en skills (sans que l'utilisateur ait à le demander)

Dans chaque projet (dossier enfant), tout agent transforme **lui-même** ce qu'on lui fait faire de façon répétable en skill projet, pour qu'un autre agent, sans aucun contexte, refasse la même chose de la même manière.

**Quand** : à la fin d'une tâche, si l'utilisateur a imposé ou validé une manière de faire réutilisable : procédure (déploiement, migration, release, génération de code/assets, lancement des tests), convention (nommage, structure, style, commandes à utiliser ou à éviter), correction donnée (« non, fais plutôt comme ça »), ou enchaînement d'étapes découvert avec effort. Pas pour un fait ponctuel, ni pour ce que le code ou le README disent déjà.

**Comment** :
1. Avant de créer, liste `<projet>/.claude/skills/` : si un skill couvre le sujet, **mets-le à jour** plutôt que d'en créer un second.
2. Écris `<projet>/.claude/skills/<nom-kebab>/SKILL.md` avec le frontmatter `name` et `description` (la description dit *quand* l'utiliser, avec les mots que l'utilisateur emploierait : c'est ce qui permet à un autre agent de le trouver). Corps : étapes exactes dans l'ordre, commandes réelles, chemins, pièges rencontrés, et **la manière précise voulue par l'utilisateur** (ses consignes, ses corrections). Fichiers longs dans `references/`.
3. Contenu vérifié uniquement : ce qui a réellement fonctionné, pas de supposition. Jamais de secret (jeton, mot de passe, `.env`, connexions Taskovra).
4. Une ligne à l'utilisateur en fin de réponse : « Skill `<nom>` créé/mis à jour ». Pas de question préalable.
5. Ajoute aussi la décision technique au lidspace du projet (MCP `lidboard-projet-dev`) si elle relève de la doc technique.
6. Les skills sont versionnés avec le projet : les inclure dans les commits **uniquement avec l'accord de l'utilisateur** (règle générale : jamais de commit sans feu vert).

**Au début d'une tâche** : parcours `<projet>/.claude/skills/` et applique le skill correspondant s'il existe, avant d'improviser.
