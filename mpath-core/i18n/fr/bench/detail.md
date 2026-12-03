Date d'évaluation : 2026-12-01 ; Apple M2 Max (12 cœurs, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Latence du plan de données

Unité dans le tableau : `ns`, plus bas est mieux ; la boucle de 1 k paquets est moyennée par paquet.

| Référence                                       |     Moyenne |
| ------------------------ | ----------: |
| Encodage/décodage d'en-tête de trame de données |        60.8 |
| Encodage/décodage de trame ACK                  |       104.0 |
| Boucle de 1 k paquets (par paquet)              |     1,067.6 |
| Réassemblage hors ordre, 4 chemins, 1 MiB       |   139,725.3 |
| Récupération SACK, 4 chemins, 5 % de pertes     | 1,610,945.6 |

### Débit du plan de données

Unité dans le tableau : `GiB/s`, plus haut est mieux.

| Référence                                       | Débit |
| ------------------------ | ----: |
| Encodage/décodage d'en-tête de trame de données | 19.93 |
| Réassemblage hors ordre, 4 chemins, 1 MiB       |  6.99 |
| Récupération SACK, 4 chemins, 5 % de pertes     |  0.75 |

La boucle de 1 k paquets atteint 0.94 Mpps.

### Méthode d'évaluation

Chaque référence est préchauffée indépendamment pendant 3 s, puis 100 échantillons sont collectés pour en tirer la moyenne. L'encodage/décodage des en-têtes et des trames ACK utilise une charge utile de 1 300 octets ; la récupération à 4 chemins est fixée à 5 % de pertes et 1.3 MB au total ; le réassemblage hors ordre utilise un message de 1 MiB, chaque bloc arrivant hors ordre.

### Reproduction

```sh
cargo bench -p mpath-core --bench core_hotpath
```
