Timp de evaluare: 2026-12-01; Apple M2 Max (12 nuclee, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Latență pe planul de date

Unitatea din tabel este `ns`, cu cât mai mic cu atât mai bun; bucla de 1k pachete, mediat pe pachet.

| Referință                             |       Medie |
| ------------------------ | ----------: |
| Codare/decodare antet cadru de date   |        60.8 |
| Codare/decodare cadru ACK             |       104.0 |
| TX/RX buclă 1k pachete (per pachet)   |     1,067.6 |
| Reasamblare în dezordine 1 MiB, 4 căi |   139,725.3 |
| Recuperare SACK, 4 căi, 5% pierdere   | 1,610,945.6 |

### Debit pe planul de date

Unitatea din tabel este `GiB/s`, cu cât mai mare cu atât mai bun.

| Referință                             | Debit |
| ------------------------ | ----: |
| Codare/decodare antet cadru de date   | 19.93 |
| Reasamblare în dezordine 1 MiB, 4 căi |  6.99 |
| Recuperare SACK, 4 căi, 5% pierdere   |  0.75 |

Bucla de 1k pachete: 0.94 Mpps.

### Metodologie de evaluare

Fiecare referință se preîncălzește independent timp de 3 secunde, apoi se colectează 100 de mostre pentru a se calcula media. Codarea/decodarea antetului de cadru și a cadrelor ACK utilizează o sarcină de 1300 de octeți; recuperarea pe 4 căi are 5% pierdere fixă și volum total de 1.3 MB; reasamblarea în dezordine utilizează un mesaj de 1 MiB, fiecare fragment ajungând în dezordine.

### Reproducere

```sh
cargo bench -p mpath-core --bench core_hotpath
```
