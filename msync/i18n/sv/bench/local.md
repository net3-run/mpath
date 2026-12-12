### Lokal loopback

En loopback-anslutning har ingen nätverksfördröjning eller paketförlust och används för att observera protokoll, hashning och diskbelastning. Testmaskinen är en Apple M2 Max (12 kärnor, 64 GiB) med macOS 27.0.1; `msync` körs i loopback med fyra UDP-portar via `serve` och `sync`, medan `rsync 3.5.2` utför lokal katalogkopiering. Varje grupp körs omväxlande fem gånger och medianvärdet tas. En fullständig SHA-256-verifiering utförs före och efter överföringen, och felsökningsloggar stängs av.

`rsync`-inkrementaler använder `--no-whole-file --modify-window=-1` för att undvika att undersekundsändringar missas på grund av den standardmässiga tidsupplösningen på en sekund; `rsync` använder `--delete` och `msync` använder `--no-gitignore` för att matcha `rsync` fullständig katalogstruktur.

Fullständig synkronisering:

| Scenario           | Antal filer |   Datamängd |   msync | rsync -a | Tidsförhållande |
| :------------- | -----: | -------: | ------: | -------: | -----: |
| Blandad belastning, en fil |   1002 | 1153 MiB | 1227 ms |  1645 ms |  1.34x |
| Små filer         |   5000 |  9.6 MiB |  788 ms |   808 ms |  1.03x |
| Källkodsarkiv       |   3009 | 62.5 MiB |  632 ms |   683 ms |  1.08x |
| Crate-källa       |   8227 |  425 MiB | 2682 ms |  2383 ms |  0.89x |

Maximalt minnesbruk:

| Scenario           |   msync |   rsync |
| :------------- | ------: | ------: |
| Blandad belastning, en fil | 568 MiB | 9.2 MiB |
| Små filer         |  26 MiB | 9.3 MiB |
| Källkodsarkiv       |  74 MiB |  10 MiB |
| Crate-källa       |  85 MiB |  23 MiB |

Inkrementell synkronisering, där 4 KiB i den största filen skrivs om; i scenariot med en enskild fil skrivs ytterligare 1 MiB om:

| Scenario           |        Ändringsvolym |   msync | rsync -a | Tidsförhållande |
| :------------- | ------------: | ------: | -------: | -----: |
| Blandad belastning, en fil | 1 MiB + 4 KiB | 1131 ms |   927 ms |  0.82x |
| Källkodsarkiv       |         4 KiB |   78 ms |   129 ms |  1.65x |
| Crate-källa       |         4 KiB |   72 ms |   199 ms |  2.76x |

I scenariot med en enskild fil och fullständig synkronisering överför `msync` i stabilt tillstånd cirka 539 MiB på linjen, medan `rsync` överför hela de ursprungliga 1153 MiB. Komprimerbar text minskar avsevärt efter zstd-komprimering, medan okomprimerbara slumpmässiga segment i stort sett behåller sin ursprungliga storlek. I inkrementella scenarier överför `msync` endast 24–62 KiB i blocksammanfattningar och ändrade block; övriga block återanvänds från den lokala gamla filen.

Eftersom loopback-bandbredden är riklig och fördröjningen nära noll är `rsync`s lokala inkrementella återuppbyggnad redan tillräckligt snabb, varför `msync` i det inkrementella enskilda filsценарiet är långsammare än `rsync`. Flaskhalsen för inkrementell synkronisering på publika nätverksanslutningar är tur- och returfördröjningen, inte den lokala disken. I sådana fall är `msync` blockbaserade överföring och lokala återanvändning mer fördelaktiga, se de faktiska data från publika nätverk i föregående avsnitt.

`msync` maximala minnesbruk är högre än `rsync`s, främst på grund av `hio` mottagarsidpool och `mpath` fönster för data under överföring. För närvarande reserveras minnet baserat på toppvärdet, men detta kan i framtiden justeras nedåt utifrån vägens MTU och antalet bytes under överföring.

Reproduktion:

```sh
./msync/bench/rsync_bench.py --runs 5 \
  --corpus repo=/var/tmp/msync-real/repo \
  --corpus crates=/var/tmp/msync-real/registry
```
