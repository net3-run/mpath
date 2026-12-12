### Lokal loopback

Loopback-forbindelsen har ingen nettverksforsinkelse eller pakketap, og brukes til å observere protokoll-, hash- og diskbelastning. Testmaskinen er en Apple M2 Max (12 kjerner, 64 GiB) med macOS 27.0.1; `msync` kjøres over fire UDP-porter via `serve` og `sync` i loopback, og `rsync 3.5.2` utfører lokal katalogkopiering. Hver gruppe kjøres vekselvis 5 ganger, og medianverdien tas. Full SHA-256-verifisering utføres før og etter overføring, og feilsøkningslogger er deaktivert.

`rsync`-inkrementell bruker `--no-whole-file --modify-window=-1` for å unngå at standard sekundnøyaktig endringstidspunkt overseer endringer på under ett sekund; `rsync` bruker `--delete`, og `msync` bruker `--no-gitignore` for å samsvarer med `rsync` vedrørende hel katalog.

Full synkronisering:

| Scenario           | Filantall |   Datamengde |   msync | rsync -a | Tidsforhold |
| :------------- | -----: | -------: | ------: | -------: | -----: |
| Blandet belastning, én fil |   1002 | 1153 MiB | 1227 ms |  1645 ms |  1.34x |
| Små filer         |   5000 |  9.6 MiB |  788 ms |   808 ms |  1.03x |
| Kildekodearkiv       |   3009 | 62.5 MiB |  632 ms |   683 ms |  1.08x |
| crate-kilde       |   8227 |  425 MiB | 2682 ms |  2383 ms |  0.89x |

Toppminne:

| Scenario           |   msync |   rsync |
| :------------- | ------: | ------: |
| Blandet belastning, én fil | 568 MiB | 9.2 MiB |
| Små filer         |  26 MiB | 9.3 MiB |
| Kildekodearkiv       |  74 MiB |  10 MiB |
| crate-kilde       |  85 MiB |  23 MiB |

Inkrementell synkronisering, der 4 KiB i den største filen endres; i enkeltfilscenarioet endres ytterligere 1 MiB:

| Scenario           |        Endringsmengde |   msync | rsync -a | Tidsforhold |
| :------------- | ------------: | ------: | -------: | -----: |
| Blandet belastning, én fil | 1 MiB + 4 KiB | 1131 ms |   927 ms |  0.82x |
| Kildekodearkiv       |         4 KiB |   78 ms |   129 ms |  1.65x |
| crate-kilde       |         4 KiB |   72 ms |   199 ms |  2.76x |

I fullsynkronisering av én fil overfører `msync` i steady state omtrent 539 MiB, mens `rsync` overfører de opprinnelige 1153 MiB; komprimerbar tekst reduseres kraftig etter zstd, mens ukomprimerbare tilfeldige segmenter stort sett beholder sin opprinnelige størrelse. I inkrementelle scenarier overfører `msync` bare 24 til 62 KiB i blokksummer og endrede blokker; de øvrige blokkene gjenbrukes fra den lokale gamle filen.

Loopback-båndbredden er tilstrekkelig og forsinkelsen nær null, så `rsync`-sin lokale inkrementelle gjenoppbygging er allerede rask nok; derfor er `msync` saktere enn `rsync` ved inkrementell overføring av én fil. Over offentlige nettverk er den inkrementelle flaskehalsen rundreisetiden, ikke den lokale disken. Da har `msync`s blokkvise overføring og lokale gjenbruk en klar fordel – se de faktiske dataene fra offentlige nettverk i forrige avsnitt.

`msync` har høyere toppminne enn `rsync`, hovedsakelig på grunn av `hio`s mottakssidepulje og `mpath`s vindu for data underveis. For øyeblikket reserveres det ut fra toppverdiene, men dette kan senere strammes inn basert på MTU per sti og antall bytes underveis.

Reprodusering:

```sh
./msync/bench/rsync_bench.py --runs 5 \
  --corpus repo=/var/tmp/msync-real/repo \
  --corpus crates=/var/tmp/msync-real/registry
```
