### Lokālā cilpa

Cilpas saitē nav tīkla aiztures un pakotņu zudumu, tāpēc to izmanto, lai novērotu protokola, hasēšanas un diska slodzi. Testa dators ir Apple M2 Max (12 kodoli, 64 GiB), macOS 27.0.1; `msync` cilpas režīmā darbojas ar četriem UDP portiem, izmantojot `serve` un `sync`, bet `rsync 3.5.2` veic lokālā direktorija kopēšanu. Katra konfigurācija tiek palaista pārmaiņus 5 reizes, ņemot mediānu; pirms un pēc pārraides tiek pārbaudīts pilnais SHA-256, un atkļūdošanas žurnāli ir izslēgti.

`rsync` inkrementālajai pārraidei tiek izmantoti parametri `--no-whole-file --modify-window=-1`, lai izvairītos no sekundēs mērāmās modifikācijas laika dēļ nepamanītām subsekundes izmaiņām; `rsync` izmanto `--delete`, bet `msync` izmanto `--no-gitignore`, lai direktorija sakristu ar `rsync` pilno struktūru.

Pilnā sinhronizācija:

| Scenārijs | Failu skaits | Datu apjoms | msync | rsync -a | Laika attiecība |
| :------------- | -----: | -------: | ------: | -------: | -----: |
| Vienas faila jaukta slodze | 1002 | 1153 MiB | 1227 ms | 1645 ms | 1.34x |
| Sīki faili | 5000 | 9.6 MiB | 788 ms | 808 ms | 1.03x |
| Izejas koda repozitorijs | 3009 | 62.5 MiB | 632 ms | 683 ms | 1.08x |
| crate avots | 8227 | 425 MiB | 2682 ms | 2383 ms | 0.89x |

Maksimālais atmiņas patēriņš:

| Scenārijs | msync | rsync |
| :------------- | ------: | ------: |
| Vienas faila jaukta slodze | 568 MiB | 9.2 MiB |
| Sīki faili | 26 MiB | 9.3 MiB |
| Izejas koda repozitorijs | 74 MiB | 10 MiB |
| crate avots | 85 MiB | 23 MiB |

Inkrementālā sinhronizācija, mainot 4 KiB lielākajā failā; viena faila scenārijā papildus tiek mainīts 1 MiB:

| Scenārijs | Izmaiņu apjoms | msync | rsync -a | Laika attiecība |
| :------------- | ------------: | ------: | -------: | -----: |
| Vienas faila jaukta slodze | 1 MiB + 4 KiB | 1131 ms | 927 ms | 0.82x |
| Izejas koda repozitorijs | 4 KiB | 78 ms | 129 ms | 1.65x |
| crate avots | 4 KiB | 72 ms | 199 ms | 2.76x |

Viena faila pilnās sinhronizācijas scenārijā `msync` stabilās pārraides apjoms ir aptuveni 539 MiB, bet `rsync` pārraida sākotnējos 1153 MiB; saspiežams teksts pēc zstd apstrādes kļūst ievērojami mazāks, savukārt nesaspiežami nejauši dati saglabā gandrīz sākotnējo apjomu. Inkrementālajā scenārijā `msync` pārraida tikai 24 līdz 62 KiB lielus bloku kontroļsummas un mainītos blokus, bet pārējos blokus atkārtoti izmanto no lokālā vecā faila.

Cilpas joslas platums ir pietiekams un aizture ir tuvu nullei, tāpēc `rsync` lokālā inkrementālā pārveidošana jau ir pietiekami ātra; tādēļ viena faila inkrementālajā scenārijā `msync` darbojas lēnāk par `rsync`. Publiskā tīkla inkrementālās sinhronizācijas ierobežojošais faktors ir turp un atpakaļ aizture, nevis lokālais disks; šādā situācijā `msync` pārraide pa blokiem un lokālā datu atkārtota izmantošana dod lielāku priekšrocību — skatīt iepriekšējā sadaļā sniegtos reālā publiskā tīkla datus.

`msync` maksimālais atmiņas patēriņš ir lielāks nekā `rsync`, galvenokārt `hio` saņemšanas lapu pulka un `mpath` starpā esošo datu loga dēļ. Pašlaik atmiņa tiek rezervēta atbilstoši maksimālajam patēriņam; turpmāk to var samazināt, ņemot vērā ceļa MTU un starpā esošo baitu skaitu.

Atkārtošana:

```sh
./msync/bench/rsync_bench.py --runs 5 \
  --corpus repo=/var/tmp/msync-real/repo \
  --corpus crates=/var/tmp/msync-real/registry
```
