Dáta tástála：2026-12-01；Apple M2 Max（12 núicléas，64 GiB），macOS arm64，`rustc 1.102.0-nightly`。

### Moill slabhra sonraí

Aonaidh sa tábla `ns`, is fearr iad is lú; slóip 1k phacáiste ar gach pacáiste.

| Béim                                               |        Meán |
| ------------------------ | ----------: |
| Eangairt/dhíchódú ceannpháirc slabhra sonraí       |        60.8 |
| Eangairt/dhíchódú fráma ACK                        |       104.0 |
| Slóip 1k phacáiste (in aghaidh an phacáiste)       |     1,067.6 |
| Athchóiriú 1 MiB ceithre mbealaigh as kord         |   139,725.3 |
| Athshlánú SACK 4 mbealaigh 5% caillteanas pacáistí | 1,610,945.6 |

### Thróth slabhra sonraí

Aonaidh sa tábla `GiB/s`, is fearr iad is mó.

| Béim                                               | Thróth |
| ------------------------ | ----: |
| Eangairt/dhíchódú ceannpháirc slabhra sonraí       |  19.93 |
| Athchóiriú 1 MiB ceithre mbealaigh as kord         |   6.99 |
| Athshlánú SACK 4 mbealaigh 5% caillteanas pacáistí |   0.75 |

Slóip 1k phacáiste: 0.94 Mpps.

### Modh tástála

Tugann gach béim 3 soicind réamhthé neamhspleách, ansin toghann 100 sampla a mheán. Úsáideann eangairt/dhíchódú ceannpháircí agus ACK lucht 1300 bheadán; tá an athshlánú ceithre mbealaigh suite ag 5% caillteanas pacáistí agus 1.3 MB iomlán; úsáideann an athchóiriú as kord teacht 1 MiB, gach bloc ag teacht as kord.

### Athchruthú

```sh
cargo bench -p mpath-core --bench core_hotpath
```
