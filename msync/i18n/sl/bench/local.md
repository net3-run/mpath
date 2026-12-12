### Lokalna povratna zanka

Povratna povezava nima omrežne zakasnitve in izgube paketov ter služi opazovanju protokolov, stroškov zgoščevanja in diska. Testni računalnik je Apple M2 Max (12 jeder, 64 GiB), macOS 27.0.1; `msync` teče v povratni zanki prek UDP na štirih vratih z `serve` in `sync`, `rsync 3.5.2` pa izvaja lokalno kopiranje imenikov. Vsaka skupina se izmenično izvede 5-krat in vzame mediano; pred in po prenosu se preveri celoten SHA-256, dnevniki za odpravljanje napak pa so izklopljeni.

`rsync` pri inkrementalnem prenosu uporablja `--no-whole-file --modify-window=-1`, da privzeta ločljivost časa spremembe na sekunde ne spregleda podsekundnih sprememb; `rsync` uporablja `--delete`, `msync` pa `--no-gitignore`, da se popolni imenik ujema z `rsync`.

Popolna sinhronizacija:

| Scenarij           | Št. datotek |   Količina podatkov |   msync | rsync -a | Razmerje časov |
| :------------- | -----: | -------: | ------: | -------: | -----: |
| Mešana obremenitev ene datoteke |   1002 | 1153 MiB | 1227 ms |  1645 ms |  1.34x |
| Majhne datoteke         |   5000 |  9.6 MiB |  788 ms |   808 ms |  1.03x |
| Repozitorij izvorne kode       |   3009 | 62.5 MiB |  632 ms |   683 ms |  1.08x |
| Vir crate       |   8227 |  425 MiB | 2682 ms |  2383 ms |  0.89x |

Najvišja poraba pomnilnika:

| Scenarij           |   msync |   rsync |
| :------------- | ------: | ------: |
| Mešana obremenitev ene datoteke | 568 MiB | 9.2 MiB |
| Majhne datoteke         |  26 MiB | 9.3 MiB |
| Repozitorij izvorne kode       |  74 MiB |  10 MiB |
| Vir crate       |  85 MiB |  23 MiB |

Inkrementalna sinhronizacija, prepiše 4 KiB v največji datoteki, v scenariju z eno datoteko pa dodatno prepiše 1 MiB:

| Scenarij           |        Obseg sprememb |   msync | rsync -a | Razmerje časov |
| :------------- | ------------: | ------: | -------: | -----: |
| Mešana obremenitev ene datoteke | 1 MiB + 4 KiB | 1131 ms |   927 ms |  0.82x |
| Repozitorij izvorne kode       |         4 KiB |   78 ms |   129 ms |  1.65x |
| Vir crate       |         4 KiB |   72 ms |   199 ms |  2.76x |

V scenariju popolne sinhronizacije ene datoteke `msync` v stabilnem stanju prenese približno 539 MiB, `rsync` pa prenese izvirnih 1153 MiB; stisljivo besedilo se po zstd močno zmanjša, nestisljivi naključni odseki pa v glavnem ohranijo prvotno velikost. V inkrementalnem scenariju `msync` prenese le 24 do 62 KiB povzetkov blokov in spremenjenih blokov, preostale bloke pa ponovno uporabi iz lokalne stare datoteke.

Povratna povezava ima dovolj pasovne širine in skoraj nično zakasnitev, lokalna inkrementalna rekonstrukcija z `rsync` pa je že dovolj hitra, zato je inkrementalni `msync` pri eni datoteki počasnejši od `rsync`. Pri povezavah v javnem omrežju je ozko grlo inkrementalnega prenosa povratna zakasnitev in ne lokalni disk; takrat imata prenos po blokih in lokalna ponovna uporaba pri `msync` prednost, glejte podatke iz resničnega javnega omrežja v prejšnjem razdelku.

Najvišja poraba pomnilnika pri `msync` je višja kot pri `rsync`, predvsem zaradi nabora sprejemnih strani v `hio` in okna v prenosu v `mpath`. Trenutno je rezerviran glede na vrh, pozneje pa ga je mogoče zmanjšati glede na MTU poti in bajte v prometu.

Reprodukcija:

```sh
./msync/bench/rsync_bench.py --runs 5 \
  --corpus repo=/var/tmp/msync-real/repo \
  --corpus crates=/var/tmp/msync-real/registry
```
