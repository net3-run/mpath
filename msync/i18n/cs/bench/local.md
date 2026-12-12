### Lokální loopback

Loopbackové spojení nemá síťovou latenci ani ztráty paketů a slouží k pozorování protokolu, hasování a diskové zátěže. Testovací stroj: Apple M2 Max (12 jader, 64 GiB), macOS 27.0.1; `msync` běží v loopbacku přes UDP na čtyřech portech pomocí `serve` a `sync`, `rsync 3.5.2` provádí lokální kopírování adresářů. Každá skupina se spustí střídavě 5krát a vezme se medián; před i po přenosu se ověří úplný SHA-256, ladicí protokoly se vypnou.

Inkrementální přenos v `rsync` používá `--no-whole-file --modify-window=-1`, aby výchozí kontrola času modifikace na sekundovou úroveň nezachytila přepsání kratší než sekunda; `rsync` používá `--delete` a `msync` používá `--no-gitignore`, aby byl obsah adresáře v souladu s `rsync`.

Úplná synchronizace:

| Scénář | Počet souborů | Objem dat | msync | rsync -a | Poměr času |
| :------------- | -----: | -------: | ------: | -------: | -----: |
| Smíšená zátěž jednoho souboru | 1002 | 1153 MiB | 1227 ms | 1645 ms | 1.34x |
| Malé soubory | 5000 | 9.6 MiB | 788 ms | 808 ms | 1.03x |
| Úložiště zdrojového kódu | 3009 | 62.5 MiB | 632 ms | 683 ms | 1.08x |
| Zdroj crate | 8227 | 425 MiB | 2682 ms | 2383 ms | 0.89x |

Maximální paměť:

| Scénář | msync | rsync |
| :------------- | ------: | ------: |
| Smíšená zátěž jednoho souboru | 568 MiB | 9.2 MiB |
| Malé soubory | 26 MiB | 9.3 MiB |
| Úložiště zdrojového kódu | 74 MiB | 10 MiB |
| Zdroj crate | 85 MiB | 23 MiB |

Inkrementální synchronizace: v největším souboru se přepíše 4 KiB, ve scénáři jednoho souboru se navíc přepíše 1 MiB:

| Scénář | Objem změn | msync | rsync -a | Poměr času |
| :------------- | ------------: | ------: | -------: | -----: |
| Smíšená zátěž jednoho souboru | 1 MiB + 4 KiB | 1131 ms | 927 ms | 0.82x |
| Úložiště zdrojového kódu | 4 KiB | 78 ms | 129 ms | 1.65x |
| Zdroj crate | 4 KiB | 72 ms | 199 ms | 2.76x |

Ve scénáři úplného přenosu jednoho souboru dosahuje `msync` v ustáleném stavu přenosového objemu přibližně 539 MiB, zatímco `rsync` přenáší původních 1153 MiB; komprimovatelný text se po zpracování zstd výrazně zmenší, nekomprimovatelné náhodné úseky si v zásadě zachovají původní velikost. V inkrementálním scénáři `msync` přenáší pouze 24 až 62 KiB souhrnů bloků a změněných bloků, zbývající bloky se znovu použijí ze starých lokálních souborů.

Loopbacková šířka pásma je dostatečná a latence se blíží nule, takže inkrementální rekonstrukce `rsync` na lokálním stroji již je dostatečně rychlá, a proto je inkrementální přenos `msync` u jednoho souboru pomalejší než `rsync`. U veřejného internetového spojení je úzkým místem inkrementálního přenosu doba cesty tam a zpět, nikoli lokální disk; v takovém případě má `msync` díky přenosu po blocích a lokálnímu opětovnému použití výhod – viz skutečná data z veřejného internetu v předchozím oddílu.

Maximální paměť `msync` je vyšší než u `rsync`, což je způsobeno především přijímacími stránkovými vyrovnávacími paměťmi `hio` a oknem probíhajících operací `mpath`. Nyní se paměť rezervuje podle maximální hodnoty; později ji lze omezit podle MTU cesty a počtu probíhajících bajtů.

Reprodukce:

```sh
./msync/bench/rsync_bench.py --runs 5 \
  --corpus repo=/var/tmp/msync-real/repo \
  --corpus crates=/var/tmp/msync-real/registry
```
