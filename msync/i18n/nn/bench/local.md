### Lokal loopback

Loopback-koplingar har ingen nettverksforsinking eller pakketap og blir brukte til å observere protokollar, hashing og diskbelastning. Testmaskina er ein Apple M2 Max (12 kjernar, 64 GiB) med macOS 27.0.1; `msync` køyrer loopback over fire UDP-portar med `serve` og `sync`, medan `rsync 3.5.2` utfører lokal katalogkopiering. Kvar gruppe blir køyrd vekselvis fem gonger, og medianverdien blir teken. SHA-256-verifisering av heile datamengda blir utført før og etter overføringa, og feilsøkjingsloggar er slått av.

Inkrementell synkronisering med `rsync` bruker `--no-whole-file --modify-window=-1` for å unngå at endringar på mindre enn eitt sekund blir oversette på grunn av standardmodifiseringstida i sekundintervall. `rsync` bruker `--delete`, medan `msync` bruker `--no-gitignore` for å samsvare med `rsync` når det gjeld heile katalogstrukturen.

Fulle synkroniseringar:

| Scenario           | Filtal |   Datamengd |   msync | rsync -a | Tidsforhold |
| :------------- | -----: | -------: | ------: | -------: | -----: |
| Blanda belastning med éin fil |   1002 | 1153 MiB | 1227 ms |  1645 ms |  1.34x |
| Små filar         |   5000 |  9.6 MiB |  788 ms |   808 ms |  1.03x |
| Kjeldekodearkiv       |   3009 | 62.5 MiB |  632 ms |   683 ms |  1.08x |
| crate-kjelde       |   8227 |  425 MiB | 2682 ms |  2383 ms |  0.89x |

Maksimal minnebruk:

| Scenario           |   msync |   rsync |
| :------------- | ------: | ------: |
| Blanda belastning med éin fil | 568 MiB | 9.2 MiB |
| Små filar         |  26 MiB | 9.3 MiB |
| Kjeldekodearkiv       |  74 MiB |  10 MiB |
| crate-kjelde       |  85 MiB |  23 MiB |

Inkrementell synkronisering, der 4 KiB blir endra i den største fila; i scenariot med éin fil blir dessutan 1 MiB endra:

| Scenario           |        Endringsmengd |   msync | rsync -a | Tidsforhold |
| :------------- | ------------: | ------: | -------: | -----: |
| Blanda belastning med éin fil | 1 MiB + 4 KiB | 1131 ms |   927 ms |  0.82x |
| Kjeldekodearkiv       |         4 KiB |   78 ms |   129 ms |  1.65x |
| crate-kjelde       |         4 KiB |   72 ms |   199 ms |  2.76x |

I scenariot med full synkronisering av éin fil overfører `msync` om lag 539 MiB under stabile forhold, medan `rsync` overfører dei opphavlege 1153 MiB. Komprimerbar tekst blir kraftig redusert etter zstd-komprimering, medan ikkje-komprimerbare tilfeldige segment i hovudsak beheld den opphavlege storleiken. I inkrementelle scenario overfører `msync` berre 24 til 62 KiB med blokkreferansar og endringsblokker; resten av blokkane blir henta frå den gamle lokale fila.

Loopback-bandbreidda er rikeleg og forsinkinga nær null, så den lokale inkrementelle gjenoppbygginga til `rsync` er rask nok, og `msync` er saktare enn `rsync` i inkrementelle scenario med éin fil. Over offentlege nettverk er flaskehalsen ved inkrementell synkronisering returforsinkinga, ikkje den lokale disken. Då har `msync` sine blokkbaserte overføringar og lokal gjenbruk ein fordel; sjå dei faktiske dataa frå offentlege nettverk i førre avsnitt.

Maksimalminnebruken til `msync` er høgare enn til `rsync`, hovudsakleg på grunn av mottakarsidepuljen i `hio` og vindauget for underveg-data i `mpath`. No blir minnet reservert ut frå toppverdien, men det kan seinare stramast inn etter MTU for ruta og talet på byte under veg.

Reprodusering:

```sh
./msync/bench/rsync_bench.py --runs 5 \
  --corpus repo=/var/tmp/msync-real/repo \
  --corpus crates=/var/tmp/msync-real/registry
```
