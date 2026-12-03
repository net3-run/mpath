Amser gwerthuso: 2026-12-01; Apple M2 Max (12 craidd, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Oedi ar yr awyren ddata

Yr uned yn y tabl yw `ns`, a lleiaf yw gorau; mae'r dolen ôl 1k o becynnau wedi'i chyfrifo fesul pecyn.

| Meincnod                                            |      Cymedr |
| ------------------------ | ----------: |
| Codio a datgodio pennyn ffrâm ddata                 |        60.8 |
| Codio a datgodio ffrâm ACK                          |       104.0 |
| Anfon a derbyn dolen ôl 1k o becynnau (fesul pecyn) |     1,067.6 |
| Ailgynnull 1 MiB dros bedwar llwybr, allan o drefn  |   139,725.3 |
| Adfer SACK gyda 4 llwybr a 5% o golli pecynnau      | 1,610,945.6 |

### Trwybwn yr awyren ddata

Yr uned yn y tabl yw `GiB/s`, a mwyaf yw gorau.

| Meincnod                                           | Trwybwn |
| ------------------------ | ----: |
| Codio a datgodio pennyn ffrâm ddata                |   19.93 |
| Ailgynnull 1 MiB dros bedwar llwybr, allan o drefn |    6.99 |
| Adfer SACK gyda 4 llwybr a 5% o golli pecynnau     |    0.75 |

Mae'r dolen ôl 1k o becynnau yn 0.94 Mpps.

### Dull gwerthuso

Cynheswyd pob meincnod ar wahân am 3 eiliad, yna casglwyd 100 o samplau a chyfrifwyd y cymedr. Defnyddiodd codio a datgodio penynnau fframiau ac ACK lwyth 1300 o feitiau; defnyddiodd adferiad pedair llwybr 5% sefydlog o golli pecynnau a chyfanswm o 1.3 MB; defnyddiodd yr ailgynnull allan o drefn neges 1 MiB, gyda phob bloc yn cyrraedd allan o drefn.

### Ailgynhyrchu

```sh
cargo bench -p mpath-core --bench core_hotpath
```
