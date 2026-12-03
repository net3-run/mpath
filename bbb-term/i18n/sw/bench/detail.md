Muda wa tathmini: 2026-12-01; Apple M2 Max (vina 12, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Uchanganuzi wa VT

Kipimo katika jedwali ni `MiB/s`; kadiri thamani inavyokuwa kubwa, ndivyo matokeo yanavyokuwa bora; ingizo zote ni fremu moja ya skrini ya 200×60.

| Mzigo                                               | Uwezo wa usindikaji |
| --------------------------- | -----: |
| SGR inayojirudia                                    |              1039.1 |
| ASCII pekee                                         |               700.3 |
| ANSI/UTF-8 mchanganyiko                             |               673.0 |
| Kusogeza skrini                                     |               507.5 |
| CJK pekee                                           |               315.8 |
| CJK mchanganyiko                                    |               206.3 |
| ANSI/UTF-8 mchanganyiko (snapishoti inayoshikiliwa) |               662.9 |

### Tofauti na uonyeshaji

Kipimo katika jedwali ni `µs`; kadiri thamani inavyokuwa ndogo, ndivyo matokeo yanavyokuwa bora.

| Operesheni                                                  | Wastani |
| ------------------------ | ----: |
| Usimbaji wa tofauti                                         |   19.67 |
| Usimbaji wa tofauti (kuandika katika bafa inayotumika tena) |   19.90 |
| Mzunguko kamili wa tofauti                                  |   51.40 |
| Ufunguaji wa msimbo wa tofauti                              |   30.39 |
| Uonyeshaji wa ANSI                                          |   27.46 |
| Usimbaji wa tofauti wa seli moja                            |   0.419 |
| Uonyeshaji wa ANSI wa seli moja                             |   0.427 |
| Usimbaji wa tofauti wa kusogeza                             |   1.383 |
| Uonyeshaji wa ANSI wa kusogeza                              |   1.202 |

### Utabiri na usawazishaji wa hali

Kipimo cha utabiri katika jedwali ni `ns`, na vipimo vingine ni `µs`.

| Kigezo                                                                 | Wastani |
| ---------------------- | ----: |
| Utabiri wa kubonyeza kitufe                                            |    44.2 |
| Usimbaji wa tofauti wa kamusi ya SSP                                   |   47.91 |
| Ukusanyaji upya wa vipande vya SSP kwa mpangilio wa kurudi nyuma 280 B |   88.01 |

### Mbinu ya tathmini

Uchanganuzi wa VT unalishwa mara kwa mara fremu za 200×60 zilizotengenezwa mapema, ukijumuisha ASCII pekee, CJK, SGR na kusogeza skrini; tofauti na uonyeshaji hupimwa kando kwa skrini nzima na kuandika upya seli moja; utabiri hupima uwekaji kwenye foleni wa kubonyeza kitufe mara moja na mwangwi wa ndani; kipimo cha vipande vya SSP hupima ukandamizaji wa fremu 40 na ukusanyaji upya wa baiti 280 kwa mpangilio wa kurudi nyuma.

### Utoaji tena

```sh
cargo bench -p bbb-term --bench term_hotpath
```
