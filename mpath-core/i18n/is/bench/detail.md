Matsdagsetning: 2026-12-01; Apple M2 Max (12 kjarna, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Seinkun gagnaplans

Einingin í töflunni er `ns`, lægra er betra; 1k-pakka sending og móttaka í lykkju er reiknuð sem meðaltal á pakka.

| Viðmið                                                          |    Meðaltal |
| ------------------------ | ----------: |
| Kóðun og afkóðun haus gagnaramma                                |        60.8 |
| Kóðun og afkóðun ACK-ramma                                      |       104.0 |
| Sending og móttaka 1k pakka í lykkju (á pakka)                  |     1,067.6 |
| Endursamsetning 1 MiB úr fjórum leiðum með móttöku í rangri röð |   139,725.3 |
| SACK-endurheimt á 4 leiðum með 5% pakkatapi                     | 1,610,945.6 |

### Afköst gagnaplans

Einingin í töflunni er `GiB/s`, hærra er betra.

| Viðmið                                                          | Afköst |
| ------------------------ | ----: |
| Kóðun og afkóðun haus gagnaramma                                |  19.93 |
| Endursamsetning 1 MiB úr fjórum leiðum með móttöku í rangri röð |   6.99 |
| SACK-endurheimt á 4 leiðum með 5% pakkatapi                     |   0.75 |

1k-pakka sending og móttaka í lykkju nær 0.94 Mpps.

### Matsaðferð

Hvert viðmið er hitað upp sérstaklega í 3 sekúndur og síðan er meðaltal reiknað út frá 100 sýnum. Kóðun og afkóðun rammahausa og ACK nota 1300 bæta nyttihluta; endurheimt á fjórum leiðum er með fast 5% pakkatap og 1.3 MB heildarmagn; endursamsetning í rangri röð notar 1 MiB skilaboð og hver blokk berst í rangri röð.

### Endurtekning

```sh
cargo bench -p mpath-core --bench core_hotpath
```
