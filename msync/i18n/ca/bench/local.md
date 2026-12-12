### Bucle local

El bucle no presenta latència de xarxa ni pèrdua de paquets, i s'utilitza per observar el protocol, el hash i la càrrega del disc. La màquina de proves és un Apple M2 Max (12 nuclis, 64 GiB) amb macOS 27.0.1; `msync` s'executa en bucle UDP per quatre ports mitjançant `serve` i `sync`, mentre que `rsync 3.5.2` copia el directori local. Cada grup s'executa alternadament 5 vegades i se'n pren la mediana; abans i després de la transferència es verifica el SHA-256 complet, i es desactiven els registres de depuració.

`rsync` utilitza `--no-whole-file --modify-window=-1` per a les actualitzacions incrementals, evitant que la comparació basada en la data de modificació, amb granularitat de segons, passi per alt reescritures de fraccions de segon; `rsync` utilitza `--delete`, i `msync` utilitza `--no-gitignore` per alinear-se amb `rsync` en el directori complet.

Sincronització completa:

| Escenari           | Nombre de fitxers |   Volum de dades |   msync | rsync -a | Proporció de temps |
| :------------- | -----: | -------: | ------: | -------: | -----: |
| Càrrega mixta d'un sol fitxer |   1002 | 1153 MiB | 1227 ms |  1645 ms |  1.34x |
| Fitxers petits         |   5000 |  9.6 MiB |  788 ms |   808 ms |  1.03x |
| Repositori de codi font       |   3009 | 62.5 MiB |  632 ms |   683 ms |  1.08x |
| Origen de crates       |   8227 |  425 MiB | 2682 ms |  2383 ms |  0.89x |

Memòria màxima:

| Escenari           |   msync |   rsync |
| :------------- | ------: | ------: |
| Càrrega mixta d'un sol fitxer | 568 MiB | 9.2 MiB |
| Fitxers petits         |  26 MiB | 9.3 MiB |
| Repositori de codi font       |  74 MiB |  10 MiB |
| Origen de crates       |  85 MiB |  23 MiB |

Sincronització incremental: es reescriuen 4 KiB del fitxer més gran; en l'escenari d'un sol fitxer, també es reescriu 1 MiB:

| Escenari           |        Volum de canvis |   msync | rsync -a | Proporció de temps |
| :------------- | ------------: | ------: | -------: | -----: |
| Càrrega mixta d'un sol fitxer | 1 MiB + 4 KiB | 1131 ms |   927 ms |  0.82x |
| Repositori de codi font       |         4 KiB |   78 ms |   129 ms |  1.65x |
| Origen de crates       |         4 KiB |   72 ms |   199 ms |  2.76x |

En l'escenari de transferència completa d'un sol fitxer, `msync` manté un rendiment estable d'uns 539 MiB, mentre que `rsync` transmet els 1153 MiB originals; el text compressible es redueix considerablement després de compressió amb zstd, mentre que els fragments aleatoris no compressibles mantenen pràcticament la mida original. En els escenaris incrementals, `msync` només transmet els resums de blocs i els blocs modificats, de 24 a 62 KiB; la resta de blocs es reutilitzen a partir dels fitxers antics locals.

Com que l'amplada de banda del bucle és suficient i la latència és gairebé nul·la, la reconstrucció incremental local de `rsync` ja és prou ràpida; per això, en l'incremental d'un sol fitxer, `msync` és més lent que `rsync`. En enllaços públics, el coll d'ampolla de les actualitzacions incrementals és la latència d'anada i tornada, no pas el disc local; en aquest cas, la transferència per blocs i la reutilització local de `msync` ofereixen més avantatges, tal com es mostra a la secció anterior amb dades reals d'enllaços públics.

La memòria màxima de `msync` és superior a la de `rsync`, principalment a causa del grup de pàgines de recepció de `hio` i de la finestra de dades en trànsit de `mpath`. Actualment es reserva segons el pic màxim; més endavant es podrà reduir segons la MTU de la ruta i els bytes en trànsit.

Reproducció:

```sh
./msync/bench/rsync_bench.py --runs 5 \
  --corpus repo=/var/tmp/msync-real/repo \
  --corpus crates=/var/tmp/msync-real/registry
```
