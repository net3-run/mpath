Testotempo: 2026-12-01; Apple M2 Max (12 kernoj, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Latenco de la datuma ebeno

La unuoj en la tabelo estas `ns`, ju malpli, des pli bone; la 1k-paka retrocirkvito estas averaĝigita po pako.

| Testo                                                    |      Mezumo |
| ------------------------ | ----------: |
| Kodado kaj malkodado de la kapo de datumkadro            |        60.8 |
| Kodado kaj malkodado de ACK-kadro                        |       104.0 |
| Retrocirkvita sendado kaj ricevado de 1k pakoj (po pako) |     1,067.6 |
| Kvarvoja malorda rekunigado de 1 MiB                     |   139,725.3 |
| SACK-rekupero kun 4 vojoj kaj 5% da pakperdo             | 1,610,945.6 |

### Trairumo de la datuma ebeno

La unuoj en la tabelo estas `GiB/s`, ju pli, des pli bone.

| Testo                                         | Trairumo |
| ------------------------ | ----: |
| Kodado kaj malkodado de la kapo de datumkadro |    19.93 |
| Kvarvoja malorda rekunigado de 1 MiB          |     6.99 |
| SACK-rekupero kun 4 vojoj kaj 5% da pakperdo  |     0.75 |

La 1k-paka retrocirkvito atingas 0.94 Mpps.

### Testmetodo

Ĉiu testo estas sendepende antaŭvarmigata dum 3 sekundoj, poste oni kolektas 100 specimenojn por kalkuli la mezumon. La kodado kaj malkodado de kadraj kapoj kaj ACK-kadroj uzas 1300-bajtan utilan ŝarĝon; ĉe la kvarvoja rekupero la pakperdo estas fiksata je 5% kaj la totala kvanto je 1.3 MB; la malorda rekunigado uzas mesaĝon de 1 MiB, kaj ĉiu bloko alvenas malorde.

### Reproduktado

```sh
cargo bench -p mpath-core --bench core_hotpath
```
