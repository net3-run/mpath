Vrijeme evaluacije：2026-12-01；Apple M2 Max（12 jezgri，64 GiB），macOS arm64，`rustc 1.102.0-nightly`。

### Latencija podataka

Jedinice u tablici: `ns`, manje je bolje; 1k paketa povratni put amortizirano po paketu.

| Benchmark                                |     Prosjek |
| ------------------------ | ----------: |
| Kodek zaglavlja podataka                 |        60.8 |
| Kodek ACK paketa                         |       104.0 |
| 1k paketa povratni put (po paketu)       |     1,067.6 |
| 1 MiB, 4 puta, rekonstrukcija izvan reda |   139,725.3 |
| 4 puta, 5 % gubitak, SACK oporavak       | 1,610,945.6 |

### Propusnost podataka

Jedinice u tablici: `GiB/s`, veće je bolje.

| Benchmark                                | Propusnost |
| ------------------------ | ----: |
| Kodek zaglavlja podataka                 |      19.93 |
| 1 MiB, 4 puta, rekonstrukcija izvan reda |       6.99 |
| 4 puta, 5 % gubitak, SACK oporavak       |       0.75 |

Povratni put s 1k paketa: 0.94 Mpps.

### Metodologija evaluacije

Svaki benchmark neovisno se zagrijava 3 sekunde, zatim se prikupljuje 100 uzoraka za izračun prosjeka. Kodek zaglavlja i ACK-a koristi opterećenje od 1300 B; oporavak na 4 puta fiksira 5 % gubitka i ukupno 1.3 MB; rekonstrukcija izvan reda koristi poruku od 1 MiB, pri čemu svaki blok stiže izvan reda.

### Reprodukcija

```sh
cargo bench -p mpath-core --bench core_hotpath
```
