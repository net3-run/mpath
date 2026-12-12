### Helyi visszahurok

A visszahurok-csatornán nincs hálózati késleltetés és csomagvesztés, ezért protokollok, hash-ek és lemezterhelés megfigyelésére szolgál. A tesztgép egy Apple M2 Max (12 mag, 64 GiB), macOS 27.0.1 rendszerrel; az `msync` a `serve` és a `sync` négyportos UDP-s visszahuroküzemmódjában fut, míg az `rsync 3.5.2` helyi könyvtárak másolását végzi. Minden csoportot váltakozva 5 alkalommal futtatunk, és a mediánértéket vesszük figyelembe; az átvitel előtt és után teljes SHA-256-ellenőrzést végzünk, a hibakeresési naplókat pedig kikapcsoljuk.

A `rsync` inkrementális módja `--no-whole-file --modify-window=-1` opciókat használ, hogy az alapértelmezett, másodperces módosítási idő miatt ne maradjon le a századmásodperces módosítások észlelése; az `rsync` a `--delete` opciót, az `msync` pedig a `--no-gitignore` opciót használja, hogy teljes mértékben megfeleljen az `rsync` könyvtárstruktúrájának.

Teljes szinkronizálás:

| Forgatókönyv           | Fájlok száma |   Adatmennyiség |   msync | rsync -a | Időarány |
| :------------- | -----: | -------: | ------: | -------: | -----: |
| Egyetlen fájl vegyes terheléssel |   1002 | 1153 MiB | 1227 ms |  1645 ms |  1.34x |
| Kis fájlok         |   5000 |  9.6 MiB |  788 ms |   808 ms |  1.03x |
| Forráskódtár       |   3009 | 62.5 MiB |  632 ms |   683 ms |  1.08x |
| crate-forrás       |   8227 |  425 MiB | 2682 ms |  2383 ms |  0.89x |

Csúcsértékű memória:

| Forgatókönyv           |   msync |   rsync |
| :------------- | ------: | ------: |
| Egyetlen fájl vegyes terheléssel | 568 MiB | 9.2 MiB |
| Kis fájlok         |  26 MiB | 9.3 MiB |
| Forráskódtár       |  74 MiB |  10 MiB |
| crate-forrás       |  85 MiB |  23 MiB |

Inkrementális szinkronizálás: a legnagyobb fájl 4 KiB-jét módosítjuk, az egyetlen fájlt érintő forgatókönyvben további 1 MiB-t módosítunk:

| Forgatókönyv           |        Változás mérete |   msync | rsync -a | Időarány |
| :------------- | ------------: | ------: | -------: | -----: |
| Egyetlen fájl vegyes terheléssel | 1 MiB + 4 KiB | 1131 ms |   927 ms |  0.82x |
| Forráskódtár       |         4 KiB |   78 ms |   129 ms |  1.65x |
| crate-forrás       |         4 KiB |   72 ms |   199 ms |  2.76x |

A egyetlen fájlt érintő teljes szinkronizálás során az `msync` stabil üzemmódban körülbelül 539 MiB adatot továbbít, míg az `rsync` az eredeti 1153 MiB-et; a tömöríthető szöveg zstd után jelentősen kisebb lesz, a nem tömöríthető véletlenszerű szakaszok mérete pedig nagyjából változatlan marad. Az inkrementális forgatókönyvben az `msync` csak 24 és 62 KiB közötti blokk-összegzéseket és módosított blokkokat továbbít, a többi blokkot pedig a helyi régi fájlokból újrahasznosítja.

A visszahurok sávszélessége elegendő, késleltetése pedig közel nulla, ezért az `rsync` helyi inkrementális újrakonstruálása már önmagában is elég gyors. Emiatt az egyetlen fájlt érintő inkrementális műveletben az `msync` lassabb az `rsync`-nél. Nyilvános hálózati csatornán az inkrementális szinkronizálás szűk keresztmetszete nem a helyi lemez, hanem az oda-vissza késleltetés; ilyenkor az `msync` blokkonkénti továbbítása és helyi újrahasznosítása előnyösebb, lásd a fenti, valódi nyilvános hálózati adatokat.

Az `msync` csúcsértékű memóriaigénye magasabb az `rsync`-énél, főként az `hio` fogadóoldali oldaltároló-poolja és az `mpath` úton lévő ablaka miatt. Jelenleg a csúcsérték alapján tartjuk fenn a memóriaigényt, később azonban az útvonal MTU-ja és az úton lévő bájtok alapján szigorítható.

Ismételhetőség:

```sh
./msync/bench/rsync_bench.py --runs 5 \
  --corpus repo=/var/tmp/msync-real/repo \
  --corpus crates=/var/tmp/msync-real/registry
```
