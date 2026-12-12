### Buclă locală

Legătura de buclă nu are latență de rețea sau pierderi de pachete și este folosită pentru a observa protocolul, hashing-ul și overhead-ul de disc. Mașina de testare este un Apple M2 Max (12 nuclee, 64 GiB), cu macOS 27.0.1; `msync` rulează în buclă prin UDP pe patru porturi cu `serve` și `sync`, iar `rsync 3.5.2` execută copierea unui director local. Fiecare grup este rulat alternativ de 5 ori, luându-se valoarea mediană; înainte și după transfer se verifică integral SHA-256, iar jurnalele de depanare sunt dezactivate.

`rsync` folosește pentru incrementale `--no-whole-file --modify-window=-1`, pentru a evita ca modificările de sub o secundă să nu fie detectate din cauza timpului de modificare rotunjit implicit la secunde; `rsync` folosește `--delete`, iar `msync` folosește `--no-gitignore` pentru a alinia directorul complet cu `rsync`.

Sincronizare completă:

| Scenariu           | Nr. fișiere |   Volum de date |   msync | rsync -a | Raport timp |
| :------------- | -----: | -------: | ------: | -------: | -----: |
| Încărcare mixtă, un singur fișier |   1002 | 1153 MiB | 1227 ms |  1645 ms |  1.34x |
| Fișiere mici         |   5000 |  9.6 MiB |  788 ms |   808 ms |  1.03x |
| Depozit de cod sursă       |   3009 | 62.5 MiB |  632 ms |   683 ms |  1.08x |
| Sursă crate       |   8227 |  425 MiB | 2682 ms |  2383 ms |  0.89x |

Consum maxim de memorie:

| Scenariu           |   msync |   rsync |
| :------------- | ------: | ------: |
| Încărcare mixtă, un singur fișier | 568 MiB | 9.2 MiB |
| Fișiere mici         |  26 MiB | 9.3 MiB |
| Depozit de cod sursă       |  74 MiB |  10 MiB |
| Sursă crate       |  85 MiB |  23 MiB |

Sincronizare incrementală, modificând 4 KiB din cel mai mare fișier; în scenariul cu un singur fișier se mai modifică 1 MiB:

| Scenariu           |        Volum modificare |   msync | rsync -a | Raport timp |
| :------------- | ------------: | ------: | -------: | -----: |
| Încărcare mixtă, un singur fișier | 1 MiB + 4 KiB | 1131 ms |   927 ms |  0.82x |
| Depozit de cod sursă       |         4 KiB |   78 ms |   129 ms |  1.65x |
| Sursă crate       |         4 KiB |   72 ms |   199 ms |  2.76x |

În scenariul complet cu un singur fișier, `msync` atinge un debit stabil de aproximativ 539 MiB, în timp ce `rsync` transferă cei 1153 MiB originali; textul comprimabil se reduce considerabil după zstd, iar segmentele aleatorii necomprimabile își păstrează în mare parte dimensiunea inițială. În scenariul incremental, `msync` transferă doar rezumatele de bloc și blocurile modificate, între 24 și 62 KiB; restul blocurilor sunt refolosite din fișierul vechi local.

Lățimea de bandă a legăturii de buclă este suficientă, iar latența este aproape zero, astfel încât reconstrucția incrementală locală a `rsync` este deja suficient de rapidă; de aceea, în cazul incremental cu un singur fișier, `msync` este mai lent decât `rsync`. Pe o legătură publică, blocajul incremental este determinat de latența dus-întors, nu de discul local; în acest caz, transferul pe blocuri și refolosirea locală ale `msync` oferă un avantaj mai mare, vezi datele reale de pe rețeaua publică din secțiunea anterioară.

Consumul maxim de memorie al `msync` este mai mare decât cel al `rsync`, provenind în principal din pool-ul de pagini de recepție al `hio` și din fereastra de date în tranzit a `mpath`. În prezent, memoria este rezervată conform valorii maxime; ulterior, aceasta poate fi redusă în funcție de MTU-ul căii și de numărul de octeți în tranzit.

Reproducere:

```sh
./msync/bench/rsync_bench.py --runs 5 \
  --corpus repo=/var/tmp/msync-real/repo \
  --corpus crates=/var/tmp/msync-real/registry
```
