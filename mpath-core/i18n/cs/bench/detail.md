Datum hodnocení: 2026-12-01; Apple M2 Max (12 jader, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Latence datové roviny

Jedinice v tabulce `ns`, čím menší, tím lepší; 1k paketů loopback průměrováno na paket.

| Benchmark                                      |      Průměr |
| ------------------------ | ----------: |
| Kodování a dekódování hlavičky datového rámu   |        60.8 |
| Kodování a dekódování ACK rámu                 |       104.0 |
| Odesílání/příjem 1k paketů loopback (na paket) |     1,067.6 |
| Rekonstrukce 1 MiB (4 cesty, mimo pořadí)      |   139,725.3 |
| Obnovování SACK se ztrátou 5 % na 4 cestách    | 1,610,945.6 |

### Přenosová kapacita datové roviny

Jedinice v tabulce `GiB/s`, čím větší, tím lepší.

| Benchmark                                    | Přenosová kapacita |
| ------------------------ | ----: |
| Kodování a dekódování hlavičky datového rámu |              19.93 |
| Rekonstrukce 1 MiB (4 cesty, mimo pořadí)    |               6.99 |
| Obnovování SACK se ztrátou 5 % na 4 cestách  |               0.75 |

Loopback 1k paketů dosahuje 0.94 Mpps.

### Způsob hodnocení

Každý benchmark se nezávisle předehřívá 3 s, poté se sbere 100 vzorků a vypočítá se průměr. Kodování a dekódování hlaviček a ACK rámu používá 1300bytovou zátěž; obnovování na 4 cestách používá pevnou ztrátu 5 % a celkovou velikost 1.3 MB; rekonstrukce mimo pořadí používá zprávu 1 MiB, kdy každý blok přichází mimo pořadí.

### Reprodukce

```sh
cargo bench -p mpath-core --bench core_hotpath
```
