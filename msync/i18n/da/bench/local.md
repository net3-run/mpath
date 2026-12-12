### Lokal loopback

En loopback-forbindelse har ingen netværksforsinkelse eller pakketab og bruges til at observere protokollast, hashforbrug og diskbelastning. Testmaskinen er en Apple M2 Max (12 kerner, 64 GiB) med macOS 27.0.1; `msync` køres som `serve` og `sync` over fire UDP-loopback-porte, mens `rsync 3.5.2` udfører en lokal katalogkopiering. Hver gruppe køres vekselvist 5 gange, og medianværdien tages. Før og efter overførslen valideres et komplet SHA-256-checksum, og fejlfindingslogging slås fra.

`rsync` bruger `--no-whole-file --modify-window=-1` ved inkrementel synkronisering for at undgå, at standardindstillingen med sekundnøjagtig ændringstid overser under-sekundændringer; `rsync` bruger `--delete`, mens `msync` bruger `--no-gitignore` for at matche `rsync` ved at dække et komplet katalog.

Fuld synkronisering:

| Scenario           | Antal filer |   Datamængde |   msync | rsync -a | Tidforhold |
| :------------- | -----: | -------: | ------: | -------: | -----: |
| Blandet belastning med én fil |   1002 | 1153 MiB | 1227 ms |  1645 ms |  1.34x |
| Små filer         |   5000 |  9.6 MiB |  788 ms |   808 ms |  1.03x |
| Kildekodearkiv       |   3009 | 62.5 MiB |  632 ms |   683 ms |  1.08x |
| crate-kilde       |   8227 |  425 MiB | 2682 ms |  2383 ms |  0.89x |

Toppe i hukommelsesforbrug:

| Scenario           |   msync |   rsync |
| :------------- | ------: | ------: |
| Blandet belastning med én fil | 568 MiB | 9.2 MiB |
| Små filer         |  26 MiB | 9.3 MiB |
| Kildekodearkiv       |  74 MiB |  10 MiB |
| crate-kilde       |  85 MiB |  23 MiB |

Inkrementel synkronisering, hvor 4 KiB i den største fil ændres; i scenariet med én fil ændres yderligere 1 MiB:

| Scenario           |        Ændringsmængde |   msync | rsync -a | Tidforhold |
| :------------- | ------------: | ------: | -------: | -----: |
| Blandet belastning med én fil | 1 MiB + 4 KiB | 1131 ms |   927 ms |  0.82x |
| Kildekodearkiv       |         4 KiB |   78 ms |   129 ms |  1.65x |
| crate-kilde       |         4 KiB |   72 ms |   199 ms |  2.76x |

I scenariet med fuld synkronisering af én fil ligger `msync`s stabile overførselsmængde på cirka 539 MiB, mens `rsync` overfører de oprindelige 1153 MiB; komprimerbart tekstindhold reduceres markant efter zstd, mens ukomprimerbare tilfældige blokke stort set bevarer deres størrelse. I inkrementelle scenarier overfører `msync` kun 24 til 62 KiB med blokhashes og ændringsblokke; de resterende blokke genbruges fra den lokale gamle fil.

Loopback-båndbredden er rigelig, og forsinkelsen er tæt på nul, så `rsync`s lokale inkrementelle genopbygning er allerede hurtig nok; derfor er `msync` langsommere end `rsync` i det inkrementelle scenarie med én fil. På offentlige netværksforbindelser er flaskehalsen ved inkrementel synkronisering rundturstiden og ikke den lokale disk; her har `msync`s blokvis overførsel og lokale genbrug en fordel – se de faktiske data fra offentlige netværk i forrige afsnit.

`msync`s toppe i hukommelsesforbrug er højere end `rsync`s og skyldes primært `hio`s modtagelsessidepulje og `mpath`s vindue for data undervejs. Der reserveres i øjeblikket efter topværdien; senere kan det strammes efter stiens MTU og antallet af bytes undervejs.

Reproduktion:

```sh
./msync/bench/rsync_bench.py --runs 5 \
  --corpus repo=/var/tmp/msync-real/repo \
  --corpus crates=/var/tmp/msync-real/registry
```
