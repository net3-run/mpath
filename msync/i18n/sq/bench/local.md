### Rrethim lokal

Lidhja e rrethimit s'ka vonesë rrjeti as humbje paketash; përdoret për vëzhgim të protokollit, hash-it dhe ngarkesës së diskut. Makina e testit: Apple M2 Max (12 bërthama, 64 GiB), macOS 27.0.1; `msync` ekzekutohet në rrethim me katër porta UDP përmes `serve` dhe `sync`, ndërsa `rsync 3.5.2` kryen kopjimin e një direktoriu lokal. Çdo grup ekzekutohet 5 herë në mënyrë të ndërthurur dhe merret mediana; para dhe pas transferimit verifikohet SHA-256 i plotë, dhe çaktivizohen regjistrat e debug-ut.

`rsync` për sinkronizim incremental përdor `--no-whole-file --modify-window=-1`, për të shmangur mosvërejtjen e rishkrimeve nënsekondore për shkak të kohës së modifikimit me saktësi sekondash; `rsync` përdor `--delete`, ndërsa `msync` përdor `--no-gitignore` për t'u përputhur me `rsync` në drejtorin e plotë.

Sinkronizim i plotë:

| Skenari                | Numri i skedarëve |   Sasia e të dhënave |   msync | rsync -a | Raporti i kohës |
| :------------- | -----: | -------: | ------: | -------: | -----: |
| Ngarkesë e përzier me një skedar |   1002 | 1153 MiB | 1227 ms |  1645 ms |  1.34x |
| Skedarë të vegjël     |   5000 |  9.6 MiB |  788 ms |   808 ms |  1.03x |
| Repozitori i kodit burim |   3009 | 62.5 MiB |  632 ms |   683 ms |  1.08x |
| Burimi i crate      |   8227 |  425 MiB | 2682 ms |  2383 ms |  0.89x |

Pikut i memories:

| Skenari                |   msync |   rsync |
| :------------- | ------: | ------: |
| Ngarkesë e përzier me një skedar | 568 MiB | 9.2 MiB |
| Skedarë të vegjël     |  26 MiB | 9.3 MiB |
| Repozitori i kodit burim |  74 MiB |  10 MiB |
| Burimi i crate      |  85 MiB |  23 MiB |

Sinkronizim incremental: rishkrhen 4 KiB në skedarin më të madh; në skenarin me një skedar rishkrhet edhe 1 MiB:

| Skenari          |        Ndryshimi |   msync | rsync -a | Raporti i kohës |
| :------------- | ------------: | ------: | -------: | -----: |
| Ngarkesë e përzier për një skedar | 1 MiB + 4 KiB | 1131 ms |   927 ms |  0.82x |
| Repozitori i kodit burimor |         4 KiB |   78 ms |   129 ms |  1.65x |
| Burimi crate       |         4 KiB |   72 ms |   199 ms |  2.76x |

Në skenarin e transferimit të plotë të një skedari, `msync` transmeton rreth 539 MiB në gjendje të qëndrueshme, ndërsa `rsync` transmeton 1153 MiB të papërpunuar; teksti i kompresueshëm zvogëlohet ndjeshëm pas kompresimit me zstd, ndërsa segmentet e pakompresueshme të rastësishme ruajnë pothuajse madhësinë origjinale. Në skenarin incremental, `msync` transmeton vetëm përmbledhjet e blloqeve dhe blloqet e ndryshuara me madhësi nga 24 deri në 62 KiB, ndërsa blloqet e tjera ripërdoren nga skedarët e vjetër lokalë.

Meqë gjerësia e brezit e kthimur (loopback) është mjaftueshme dhe vonesa është afër zeros, rindërtimi incremental lokal i `rsync` është tashmë mjaftueshëm i shpejtë, prandaj `msync` në skenarin incremental të një skedari është më i ngadaltë se `rsync`. Pengesa e transferimit incremental në lidhjet e rrjetit publik është vonesa e rrugës së tepruar (RTT), jo disku lokal; në këtë rast, transmetimi sipas blloqeve dhe ripërdorimi lokal i `msync` janë më të favorshëm, siç tregojnë të dhënat reale nga rrjeti publik në seksionin e mëparshëm.

Përdorimi kulmor i memorisë së `msync` është më i lartë se ai i `rsync`, kryesisht për shkak të rezervuarit të faqeve të pranimit të `hio` dhe dritares së byte-eve në tranzit të `mpath`. Aktualisht rezervohet sipas vlerës kulmore; më vonë mund të zvogëlohet bazuar në MTU-në e rrugës dhe byte-et në tranzit.

Riprodhim:

```sh
./msync/bench/rsync_bench.py --runs 5 \
  --corpus repo=/var/tmp/msync-real/repo \
  --corpus crates=/var/tmp/msync-real/registry
```
