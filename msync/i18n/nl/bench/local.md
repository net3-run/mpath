### Lokale loopback

De loopbackverbinding kent geen netwerkvertraging of pakketverlies en dient om protocol-, hash- en schijfkosten te observeren. De testmachine is een Apple M2 Max (12 cores, 64 GiB), macOS 27.0.1; `msync` draait met `serve` en `sync` over vier UDP-poorten op de loopback, `rsync 3.5.2` voert een lokale directorykopie uit. Elke groep wordt afwisselend 5 keer uitgevoerd en de mediaan genomen; voor en na de overdracht wordt een volledige SHA-256-controle uitgevoerd, met debuglogging uitgeschakeld.

Voor incrementeel gebruikt `rsync` `--no-whole-file --modify-window=-1` om te voorkomen dat subsecondewijzigingen door de standaard secondenresolutie van wijzigingstijden worden gemist; `rsync` gebruikt `--delete`, `msync` gebruikt `--no-gitignore` om de volledige directory met `rsync` gelijk te trekken.

Volledige synchronisatie:

| Scenario | Aantal bestanden | Datavolume | msync | rsync -a | Tijdverhouding |
| :------------- | -----: | -------: | ------: | -------: | -----: |
| Gemengde belasting met één bestand | 1002 | 1153 MiB | 1227 ms | 1645 ms | 1.34x |
| Kleine bestanden | 5000 | 9.6 MiB | 788 ms | 808 ms | 1.03x |
| Broncoderepository | 3009 | 62.5 MiB | 632 ms | 683 ms | 1.08x |
| crate-bron | 8227 | 425 MiB | 2682 ms | 2383 ms | 0.89x |

Piekgeheugen:

| Scenario | msync | rsync |
| :------------- | ------: | ------: |
| Gemengde belasting met één bestand | 568 MiB | 9.2 MiB |
| Kleine bestanden | 26 MiB | 9.3 MiB |
| Broncoderepository | 74 MiB | 10 MiB |
| crate-bron | 85 MiB | 23 MiB |

Incrementele synchronisatie, waarbij 4 KiB in het grootste bestand wordt herschreven; in het scenario met één bestand wordt bovendien 1 MiB herschreven:

| Scenario | Wijzigingsvolume | msync | rsync -a | Tijdverhouding |
| :------------- | ------------: | ------: | -------: | -----: |
| Gemengde belasting met één bestand | 1 MiB + 4 KiB | 1131 ms | 927 ms | 0.82x |
| Broncoderepository | 4 KiB | 78 ms | 129 ms | 1.65x |
| crate-bron | 4 KiB | 72 ms | 199 ms | 2.76x |

In het volledige scenario met één bestand bedraagt de stabiele overdrachtshoeveelheid van `msync` ongeveer 539 MiB, terwijl `rsync` de oorspronkelijke 1153 MiB overdraagt; comprimeerbare tekst wordt na zstd sterk kleiner, niet-comprimeerbare willekeurige segmenten behouden vrijwel hun oorspronkelijke grootte. In het incrementele scenario draagt `msync` slechts 24 tot 62 KiB aan chunk-samenvattingen en gewijzigde chunks over; de overige chunks worden hergebruikt uit de lokale oude bestanden.

De loopbackbandbreedte is ruim voldoende en de vertraging is vrijwel nul, waardoor de lokale incrementele reconstructie van `rsync` al snel genoeg is; daarom is `msync` in het incrementele scenario met één bestand langzamer dan `rsync`. Op een openbaar netwerk is de bottleneck voor incrementen de round-tripvertraging en niet de lokale schijf; in dat geval zijn de chunkgewijze overdracht en het lokale hergebruik van `msync` in het voordeel, zie de echte openbare-netwerkgegevens in de vorige sectie.

Het piekgeheugen van `msync` is hoger dan dat van `rsync`, voornamelijk door de ontvangstpagina-pool van `hio` en het in-transitvenster van `mpath`. Momenteel wordt op piek gereserveerd; later kan dit worden teruggeschroefd op basis van de pad-MTU en het aantal in-transit bytes.

Reproductie:

```sh
./msync/bench/rsync_bench.py --runs 5 \
  --corpus repo=/var/tmp/msync-real/repo \
  --corpus crates=/var/tmp/msync-real/registry
```
