# Garder du CPU pour une app (ex. Discord) : faisabilité

Testé le 22/12/2026 sur Windows 11 Home (10.0.26300), i7-12700H (20 threads), session sans droits admin.

**Conclusion** : on ne peut pas réserver un pourcentage de CPU à une app. Lui donner une priorité haute, ou baisser celle des autres, donne le résultat cherché, sans droits admin.

## Mesures

Une app témoin et 4 processus occupés, tous limités au même thread. Un seul essai de 5 s par cas : ce sont des ordres de grandeur. Le retard est celui d'une boucle de type audio (2 ms de travail toutes les 12 ms).

| Méthode | CPU obtenu | Retard p99 | Retard max |
|---|---|---|---|
| Aucune | 18 % | 291 ms | 291 ms |
| Témoin `ABOVE_NORMAL` | 80 % | 28 ms | 30 ms |
| Témoin `HIGH` (retenu) | 94 % | 6 ms | 18 ms |
| Autres `BELOW_NORMAL` (retenu) | 85 % | 5 ms | 8 ms |
| Autres dans un Job Object plafonné à 2 % | 91 % | 10 ms | 15 ms |
| Témoin dans un Job Object, `MinRate` 3 % de la machine | 5 % | 361 ms | 361 ms |
| Témoin dans un Job Object, poids 9 | 20 % | 33 ms | 39 ms |

## Ce qui est retenu (`priority.rs`)

- Apps protégées : `HIGH_PRIORITY_CLASS` en permanence, contrôle toutes les 5 s. Jamais `REALTIME`.
- Apps freinées, avec les processus qu'elles lancent : `BELOW_NORMAL_PRIORITY_CLASS` au-dessus de 85 % de CPU pendant 10 s, levé sous 60 % pendant 30 s.
- La priorité d'origine est rendue à la désactivation, à la fermeture, et au démarrage suivant après un plantage (`priority.json`).

## Écarté

- **Job Objects** : le minimum garanti fait pire que rien ici, et un processus ne peut plus quitter un job une fois dedans. Le plafond marche, mais il bride même quand le CPU est libre.
- **Affinité** : elle interdit des cœurs en permanence, et il faudrait la poser sur toutes les autres apps.

## Droits et limites

- Discord : l'ouverture avec `PROCESS_SET_INFORMATION` est acceptée sur ses 6 processus.
- `vmmemWSL` et `vmwp` : accès refusé (erreur 5). WSL et Docker se limitent avec `processors` dans `.wslconfig`, après un redémarrage de WSL.
- Une priorité ne corrige ni le réseau, ni le GPU, ni le disque.
- **Pas encore vérifié** : l'effet de la priorité haute quand c'est WSL qui sature tous les threads.
