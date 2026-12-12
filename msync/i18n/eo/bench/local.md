### Lokala cikla reto

La cikla ligo havas neniun retan kaŭzon nek pakaĵperdon kaj utilas por observi protokolojn, haketadojn kaj diskajn kostojn. La testmaŝino estas Apple M2 Max (12 kernoj, 64 GiB), macOS 27.0.1; `msync` funkcias per kvar-havena UDP-ciklo kun `serve` kaj `sync`, dum `rsync 3.5.2` plenumas lokan dosierujan kopiadon. Ĉiu grupo estas alternite rulata 5 fojojn kaj oni prenas la median valoron; antaŭ kaj post la transdono oni kontrolas la plenan SHA-256, kaj oni malŝaltas la sencimigajn protokolojn.

`rsync` uzas `--no-whole-file --modify-window=-1` por pliigaj transdonoj, por eviti, ke la defaŭlta sekundnivela modiftempo maltrafu subsekundajn reskribojn; `rsync` uzas `--delete`, dum `msync` uzas `--no-gitignore` por agordi la plenan dosierujon same kiel `rsync`.

Plena sinkronigo:

| Scenaro           | Dosieroj |   Datumoj |   msync | rsync -a | Daŭra proporcio |
| :------------- | -----: | -------: | ------: | -------: | -----: |
| Unudosa miksa ŝarĝo |   1002 | 1153 MiB | 1227 ms |  1645 ms |  1.34x |
| Malgrandaj dosieroj         |   5000 |  9.6 MiB |  788 ms |   808 ms |  1.03x |
| Fonta deponejo       |   3009 | 62.5 MiB |  632 ms |   683 ms |  1.08x |
| crate-fonto       |   8227 |  425 MiB | 2682 ms |  2383 ms |  0.89x |

Pinta memoro:

| Scenaro           |   msync |   rsync |
| :------------- | ------: | ------: |
| Unudosa miksa ŝarĝo | 568 MiB | 9.2 MiB |
| Malgrandaj dosieroj         |  26 MiB | 9.3 MiB |
| Fonta deponejo       |  74 MiB |  10 MiB |
| crate-fonto       |  85 MiB |  23 MiB |

Pliiga sinkronigo, reskribante 4 KiB en la plej granda dosiero; en la unudosa scenaro oni krome reskribas 1 MiB:

| Scenaro           |        Ŝanĝkvanto |   msync | rsync -a | Daŭra proporcio |
| :------------- | ------------: | ------: | -------: | -----: |
| Unudosa miksa ŝarĝo | 1 MiB + 4 KiB | 1131 ms |   927 ms |  0.82x |
| Fonta deponejo       |         4 KiB |   78 ms |   129 ms |  1.65x |
| crate-fonto       |         4 KiB |   72 ms |   199 ms |  2.76x |

En la plena unudosa scenaro, la stabila sendokvanto de `msync` estas proksimume 539 MiB, dum `rsync` transdonas la originajn 1153 MiB; kunpremebla teksto post zstd forte malgrandiĝas, dum nekunpremeblaj hazardaj segmentoj esence konservas sian originan grandecon. En pliigaj scenaroj `msync` transdonas nur 24 ĝis 62 KiB da blokaj resumoj kaj ŝanĝitaj blokoj, dum la ceterajn blokojn ĝi reuzas el lokaj malnovaj dosieroj.

La cikla bendolarĝo estas sufiĉa kaj la kaŭzo proksimas al nulo; la loka pliiga rekonstruo de `rsync` jam estas sufiĉe rapida, do en unudosa pliiga scenaro `msync` estas pli malrapida ol `rsync`. Ĉe publika retligo la pliiga limŝtono estas la returna kaŭzo, ne la loka disko; tiam la bloka transdono kaj loka reuzo de `msync` estas pli avantaĝaj, vidu la realajn publikretajn datumojn en la antaŭa sekcio.

La pinta memoro de `msync` estas pli alta ol tiu de `rsync`, ĉefe pro la ricevpaĝa baseno de `hio` kaj la survoja fenestro de `mpath`. Nuntempe ĝi estas rezervata laŭ la pinta valoro; poste ĝi povos esti streĉita laŭ la voja MTU kaj survojaj bajtoj.

Riprodukto:

```sh
./msync/bench/rsync_bench.py --runs 5 \
  --corpus repo=/var/tmp/msync-real/repo \
  --corpus crates=/var/tmp/msync-real/registry
```
