### Lokálny loopback

Loopbackové spojenie nemá sieťovú latenciu ani stratu paketov, preto sa používa na pozorovanie protokolu, hasovania a diskovej záťaže. Testovací stroj je Apple M2 Max (12 jadier, 64 GiB) s macOS 27.0.1; `msync` sa spúšťa cez `serve` a `sync` na štyroch portoch v loopback režime a `rsync 3.5.2` vykonáva lokálnu replikáciu adresára. Každá skupina sa spustí striedavo 5-krát a použije sa medián; prenos sa pred a po overí úplným SHA-256 a ladené protokoly sú vypnuté.

Inkrementálny prenos `rsync` používa `--no-whole-file --modify-window=-1`, aby predvolené porovnávanie modifikácie na úrovni sekundy prehliadlo zmeny menšie než sekunda; `rsync` používa `--delete` a `msync` používa `--no-gitignore`, aby sa úplnosť adresára zhodovala s `rsync`.

Celkový synchronizačný prenos:

| Prípad použitia       | Počet súborov | Objem dát | msync | rsync -a | Pomer času |
| :------------- | -----: | -------: | ------: | -------: | -----: |
| Jednosúborová mixovaná záťaž | 1002 | 1153 MiB | 1227 ms | 1645 ms | 1.34x |
| Malé súbory | 5000 | 9.6 MiB | 788 ms | 808 ms | 1.03x |
| Úložisko zdrojového kódu | 3009 | 62.5 MiB | 632 ms | 683 ms | 1.08x |
| Zdroj crate | 8227 | 425 MiB | 2682 ms | 2383 ms | 0.89x |

Maximálna pamäť:

| Prípad použitia       | msync | rsync |
| :------------- | ------: | ------: |
| Jednosúborová mixovaná záťaž | 568 MiB | 9.2 MiB |
| Malé súbory | 26 MiB | 9.3 MiB |
| Úložisko zdrojového kódu | 74 MiB | 10 MiB |
| Zdroj crate | 85 MiB | 23 MiB |

Inkrementálna synchronizácia, pri ktorej sa v najväčšom súbore upraví 4 KiB; v jednosúborovom prípade sa navyše upraví 1 MiB:

| Prípad použitia       | Objem zmien | msync | rsync -a | Pomer času |
| :------------- | ------------: | ------: | -------: | -----: |
| Jednosúborová mixovaná záťaž | 1 MiB + 4 KiB | 1131 ms | 927 ms | 0.82x |
| Úložisko zdrojového kódu | 4 KiB | 78 ms | 129 ms | 1.65x |
| Zdroj crate | 4 KiB | 72 ms | 199 ms | 2.76x |

V jednosúborovom celkovom prenose dosahuje `msync` v stabilnom stave približne 539 MiB, zatiaľ čo `rsync` prenáša pôvodných 1153 MiB; komprimovateľný text sa po spracovaní zstd výrazne zmenší, zatiaľ čo nekompresovateľné náhodné úseky si v zásade zachovajú pôvodnú veľkosť. V inkrementálnom prípade `msync` prenáša iba 24 až 62 KiB súhrnov blokov a zmenených blokov; zvyšné bloky sa opätovne používajú zo starých lokálnych súborov.

Loopbacková šírka pásma je dostatočná a latencia je takmer nulová, takže lokálna inkrementálna rekonštrukcia `rsync` je už dostatočne rýchla. Preto je inkrementálny prenos `msync` pri jednom súbore pomalší než `rsync`. Pri inkrementálnom prenose cez verejnú sieť je úzkym hrdlom spätná latencia, nie lokálny disk; vtedy má `msync` vďaka prenosu po blokoch a lokálnemu opätovnému použitiu výhodu, ako ukazujú údaje z reálnej verejnej siete v predchádzajúcej časti.

Maximálna pamäť `msync` je vyššia než pri `rsync`, čo je spôsobené najmä prijímacou stránkou `hio` a oknom pre odoslané údaje `mpath`. Momentálne sa pamäť rezervuje podľa maximálnej hodnoty; neskôr ju možno zmenšiť podľa MTU cesty a počtu odoslaných bajtov.

Reprodukcia:

```sh
./msync/bench/rsync_bench.py --runs 5 \
  --corpus repo=/var/tmp/msync-real/repo \
  --corpus crates=/var/tmp/msync-real/registry
```
