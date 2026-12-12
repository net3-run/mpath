### Boucle locale

La boucle locale est exempte de latence réseau et de perte de paquets, ce qui permet d'observer le surcoût lié au protocole, au hachage et au disque. La machine de test est un Apple M2 Max (12 cœurs, 64 GiB) sous macOS 27.0.1 ; `msync` fonctionne en boucle UDP sur quatre ports via `serve` et `sync`, et `rsync 3.5.2` réalise la copie locale de répertoires. Chaque groupe est exécuté 5 fois en alternance, la médiane est retenue, une vérification SHA-256 complète est effectuée avant et après le transfert, et les journaux de débogage sont désactivés.

L'incrémental `rsync` utilise `--no-whole-file --modify-window=-1` afin d'éviter que l'horodatage de modification par défaut, à la seconde, ne masque une réécriture sub-seconde ; `rsync` utilise `--delete`, et `msync` utilise `--no-gitignore` pour aligner le répertoire complet sur `rsync`.

Synchronisation complète :

| Scénario              | Nb de fichiers | Volume de données |   msync | rsync -a | Rapport de durée |
| :------------- | -----: | -------: | ------: | -------: | -----: |
| Charge mixte monofichier |   1002 | 1153 MiB | 1227 ms |  1645 ms |  1.34x |
| Petits fichiers        |   5000 |  9.6 MiB |  788 ms |   808 ms |  1.03x |
| Dépôt de source        |   3009 | 62.5 MiB |  632 ms |   683 ms |  1.08x
| Source de crate |   8227 |  425 Mio | 2682 ms |  2383 ms |  0.89x |

Mémoire max :

| Scénario              |   msync |   rsync |
| :------------- | ------: | ------: |
| Charge mixte mono-fichier | 568 Mio | 9.2 Mio |
| Petits fichiers          |  26 Mio | 9.3 Mio |
| Dépôt de code source   |  74 Mio |  10 Mio |
| Source de crate     |  85 Mio |  23 Mio |

Synchronisation incrémentielle, réécriture de 4 Ko dans le plus grand fichier, réécriture supplémentaire de 1 Mio en scénario mono-fichier :

| Scénario              |        Volume de modif |   msync | rsync -a | Ratio de durée |
| :------------- | ------------: | ------: | -------: | -----: |
| Charge mixte mono-fichier | 1 Mio + 4 Ko | 1131 ms |   927 ms |  0.82x |
| Dépôt de code source   |         4 Ko |   78 ms |   129 ms |  1.65x |
| Source de crate     |         4 Ko |   72 ms |   199 ms |  2.76x |

En scénario de synchronisation complète mono-fichier, le volume de transfert en régime établi de `msync` est d'environ 539 Mio, tandis que `rsync` transfère 1153 Mio bruts ; le texte compressible est fortement réduit par zstd, les segments aléatoires non compressibles restent essentiellement de taille inchangée. En scénario incrémental, `msync` ne transfère que des résumés de blocs et des blocs modifiés de 24 à 62 Ko, les autres blocs étant réutilisés depuis l'ancien fichier local.

La bande passante de boucle locale étant suffisante et la latence quasi nulle, la reconstruction incrémentale locale de `rsync` est déjà suffisamment rapide, d'où un `msync` incrémental mono-fichier plus lent que `rsync`. Sur un lien public, le goulot d'étranglement incrémental est la latence aller-retour et non le disque local ; dans ce cas, le transfert par blocs et la réutilisation locale de `msync` sont plus avantageux, cf. les données réelles de réseau public de la section précédente.

La mémoire maximale de `msync` est supérieure à celle de `rsync`, principalement à cause du pool de pages de réception de `hio` et de la fenêtre en transit de `mpath`. La réserve est actuellement effectuée selon le pic ; elle pourra être resserrée ultérieurement selon le MTU du chemin et les octets en transit.

Reproduction :

```sh
./msync/bench/rsync_bench.py --runs 5 \
  --corpus repo=/var/tmp/msync-real/repo \
  --corpus crates=/var/tmp/msync-real/registry
```
