Ùine nan deuchainnean: 2026-12-01; Apple M2 Max (12 niùclas, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Faoimh na plana idh dàta

Aonadan sa chlàr `ns`, nas lugha is fheàrr; cearcall 1k pàirc, cuibhneas gach pàirc.

| Easbainn                                      |   Cuibhneas |
| ------------------------ | ----------: |
| Codeigeadh is dealcodeigeadh ceann-fhram dàta |        60.8 |
| Codeigeadh is dealcodeigeadh fraim ACK        |       104.0 |
| Cearcall 1k pàirc cur is faigh (gach pàirc)   |     1,067.6 |
| 1 MiB ath-chomharrachadh mì-òrdugh 4 slighean |   139,725.3 |
| 4 slighe 5% call-pàirc ath-thogail SACK       | 1,610,945.6 |

### Sruth na plana idh dàta

Aonadan sa chlàr `GiB/s`, nas motha is fheàrr.

| Easbainn                                      | Sruth |
| ------------------------ | ----: |
| Codeigeadh is dealcodeigeadh ceann-fhram dàta | 19.93 |
| 1 MiB ath-chomharrachadh mì-òrdugh 4 slighean |  6.99 |
| 4 slighe 5% call-pàirc ath-thogail SACK       |  0.75 |

Cearcall 1k pàirc: 0.94 Mpps.

### Modh nan deuchainnean

Gach easbainn: teodhachadh neo-eisimeileach 3 dhiogan, an uair sin 100 sampla air an cruinneachadh airson a' chuibhneas. Bidh codeigeadh is dealcodeigeadh ceann-fhram is fraim ACK a' cleachdadh luadh 1300 bhiot; bidh ath-thogail 4 slighean seasmhach le 5% call-pàirc is 1.3 MB gu lèir; bidh ath-chomharrachadh mì-òrdugh a' cleachdadh teachdaireachd 1 MiB, gach bloc a' ruighinn mì-òrdugh.

### Ath-dhèanamh

```sh
cargo bench -p mpath-core --bench core_hotpath
```
