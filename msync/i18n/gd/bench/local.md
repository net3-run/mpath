### Cearcall-loidhne ionadail

Chan eil dàladh lìonraidh no call pacaidean ann an cearcall-loidhne, agus thathar ga chleachdadh gus pròtacal, has agus cosgais diosg a sgrùdadh. Is e Apple M2 Max (12 cridhe, 64 GiB) an inneal-deuchainn, le macOS 27.0.1; ruithear `msync` air cearcall-loidhne UDP ceithir-phòirt le `serve` agus `sync`, agus cleachdaidh `rsync 3.5.2` gus pasgan ionadail a chopaigeadh. Ruithear gach buidheann 5 tursan mu seach agus ghabhar am meadhan; thèid SHA-256 iomlan a dhearbhadh ron ghluasad agus às a dhèidh, agus thèid clàran-deasachaidh a chur dheth.

Airson sioncronachadh meudachail, cleachdaidh `rsync` `--no-whole-file --modify-window=-1` gus casg a chur air gun aithnichear atharrachaidhean fo-shècond le clàr-ama atharrachaidh aig diog mar àbhaist; cleachdaidh `rsync` `--delete`, agus cleachdaidh `msync` `--no-gitignore` gus an dearbh phasgan iomlan a chomharrachadh ri `rsync`.

Sioncronachadh iomlan:

| Suidheachadh | Àireamh fhaidhilean | Meud dàta | msync | rsync -a | Co-mheas ùine |
| :------------- | -----: | -------: | ------: | -------: | -----: |
| Luchd-mheasgaichte aon-fhaidhle | 1002 | 1153 MiB | 1227 ms | 1645 ms | 1.34x |
| Faidhlichean beaga | 5000 | 9.6 MiB | 788 ms | 808 ms | 1.03x |
| Stòr-còd | 3009 | 62.5 MiB | 632 ms | 683 ms | 1.08x |
| Stòr crate | 8227 | 425 MiB | 2682 ms | 2383 ms | 0.89x |

Àrd-ìre cuimhne:

| Suidheachadh | msync | rsync |
| :------------- | ------: | ------: |
| Luchd-mheasgaichte aon-fhaidhle | 568 MiB | 9.2 MiB |
| Faidhlichean beaga | 26 MiB | 9.3 MiB |
| Stòras-còd     |  74 MiB |  10 MiB |
| Tùs-crate      |  85 MiB |  23 MiB |

Co-chothromachadh meudachail, ath-sgrìobhadh 4 KiB sa fhaidhle as motha, ath-sgrìobhar 1 MiB a bharrachd san t-suidheachadh aon-fhaidhle:

| Suidheachadh   |  Meud atharrachaidh |   msync | rsync -a | Co-mheas ùine |
| :------------- | ------------: | ------: | -------: | -----: |
| Luchd measgaichte aon-fhaidhle | 1 MiB + 4 KiB | 1131 ms |   927 ms |  0.82x |
| Stòras-còd     |         4 KiB |   78 ms |   129 ms |  1.65x |
| Tùs-crate      |         4 KiB |   72 ms |   199 ms |  2.76x |

Ann an suidheachadh gluaisadh làn aon-fhaidhle, gluaisidh `msync` mu 539 MiB ann an staid sheasmhach, agus gluaisidh `rsync` 1153 MiB den tùs; lùghdaichear teacsa a ghabhas brùthadh gu mòr an dèidh zstd, ach cumaidh earrannan air thuaiream nach gabh brùthadh an aon mheud. Ann an suidheachadh meudachail, cha ghluais `msync` ach geàrr-chunntasan bloighean agus bloighean atharrachaidh de 24 gu 62 KiB; ath-chleachdar na bloighean eile bhon t-seann fhaidhle ionadail.

Le bann-leathann cearcall-dhùinte gu leòr agus dàil faisg air neoni, tha ath-thogail meudachail ionadail `rsync` luath gu leòr mar-tha; mar sin, tha `msync` meudachail aon-fhaidhle nas slaodaiche na `rsync`. Air slighean lìonra poblach, is e an dàil a-rithist is a-rithist an cuingealachadh meudachail, chan e an diosg ionadail; aig an àm sin, tha gluasad bloigheach agus ath-chleachdadh ionadail `msync` nas fheàrr. Faic dàta fìor lìonra poblach na h-earrainn roimhe.

Tha cuimhne mullach `msync` nas àirde na `rsync`, sa mhòr-chuid air sgàth tasgan duilleag-gabhail `hio` agus fhuinneag ann-siubhal `mpath`. An-dràsta, glèidhte a rèir a' mhuillich; faodar a theannachadh a rèir MTU na slighe agus nan bytes ann-siubhal san àm ri teachd.

Aithris:

```sh
./msync/bench/rsync_bench.py --runs 5 \
  --corpus repo=/var/tmp/msync-real/repo \
  --corpus crates=/var/tmp/msync-real/registry
```
