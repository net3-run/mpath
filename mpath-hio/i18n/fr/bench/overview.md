Tests en boucle locale (3 implémentations × 2 scénarios) : mpath atteint un gain global d'environ 1,5× sur QUIC (débit de flux 1,68×, P50 RTT 1,38×), tandis que sur TCP le débit de flux n'est que de 0,07× et le P50 RTT de 1,45×.

![Comparaison du débit de flux et du RTT de bout en bout de mpath-hio avec les solutions concurrentes](https://x-0.kdns.fr/y1QNoZmdA-MNGNat_CK9AHWiWcabbgpnSNzuT3tMEcM)

## Comparaison avec les solutions concurrentes

### Débit de flux

Unité du tableau : `MiB/s` ; plus la valeur est élevée, mieux c'est :

| Implémentation  | Débit de flux | Par rapport à mpath | Par rapport à QUIC |
| ----- | -----: | ---------: | --------: |
| mpath |  278.4 |       1.00 |      1.68 |
| tcp   | 3846.4 |      13.82 |     23.23 |
| quinn |  165.6 |       0.59 |      1.00 |

### Latence aller-retour

Unité du tableau : `µs` ; plus la valeur est faible, mieux c'est. Format par rapport à QUIC/TCP : `rapport P50 / rapport P95` :

| Implémentation  | P50 | P95 | Par rapport à QUIC (P50/P95) | Par rapport à TCP (P50/P95) |
| ----- | --: | --: | ------------------: | -----------------: |
| mpath |  29 |  41 |         0.73 / 0.76 |        1.45 / 1.41 |
| tcp   |  20 |  29 |         0.50 / 0.54 |        1.00 / 1.00 |
| quinn |  40 |  54 |         1.00 / 1.00 |        2.00 / 1.86 |

## Chemins chauds internes

Microbenchmarks locaux avec Criterion (Apple M2 Max (12 cœurs, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Chemins chauds du zéro-copie et du pool de pages :

![Temps d'exécution des chemins chauds du zéro-copie et du pool mémoire de mpath-hio](https://x-0.kdns.fr/wMvU8or4ymoq3KBAC71TJjXrJBoCZXE87vsyIlL9Vn0)

Unité du tableau : `ns/op` ; plus la valeur est faible, mieux c'est :

| Chemin                    |   Moyenne |
| ----------------------- | -----: |
| GRO zéro-copie partagé 44 segments    |  187,2 |
| GRO copie 44 segments          | 1590,4 |
| Pool de pages seal/open 1380 B   |  183,6 |
| Copie sur tas seal/open 1380 B |  179,3 |

Émission/réception groupées UDP 64×1380 en 352,0 µs (239,3 MiB/s) ; RTT en boucle TCP : 37,2 µs ; roue temporisée : 11,5 à 40,6 ns par session.

Voir le détail complet dans la section « Détails de l'évaluation des performances » à la fin du document.
