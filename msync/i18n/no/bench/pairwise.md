### Retningsbestemte koblinger over offentlig nett

Vi kjører parvise retningsbestemte koblingstester mellom offentlige vertskaper som kan knyte seg direkte: hver kobling settes opp uavhengig én gang, deretter kjøres opptil 5 scenarier i rekkefølge for å unngå cacheavvik der «samme maskin både fungerer som klient og server». Totalt 11 koblinger og 48 gyldige scenarier; øvrige kombinasjoner er ikke tatt med pga. brannmur, NAT eller SSH-timeout.

Testmetode: UDP-aggregering over 4 porter, `highspeed`-belastningskontroll, `--no-gitignore`; motparten kjører `msync serve --once`, klienten kjører `msync push`. `rsync` bruker `-a` og samme allerede distribuerte korpus-tre som `msync`. Tidsfrist per kjøring er maks 30 s; timeout registreres som «timeout-seier», ingen verdier forfalskes.

#### Oversikt over koblinger

| Kobling     | Antall scenarier | msync totalt | rsync totalt | Samlet akselerasjon | Geometrisk gjennomsnitt per scenario |
| :-------- | -----: | ---------: | ---------: | -------: | -------------: |
| c1→sea    |      5 |     30.09s |     95.78s |    3.18x |          3.14x |
| c2→n1     |      5 |     21.87s |     79.64s |    3.64x |          3.70x |
| c3→sea    |      5 |     30.18s |     82.54s |    2.74x |          2.69x |
| local→sea |      5 |      2.94s |      6.72s |    2.28x |          2.13x |
| s1→n1     |      5 |     19.27s |     40.81s |    2.12x |          2.10x |
| c2→sea    |      5 |     33.39s |     95.28s |    2.85x |          2.84x |
| s1→sea    |      5 |     40.37s |     89.59s |    2.22x |          2.18x |
| c1→n1     |      4 |     16.89s |     33.97s |    2.01x |          2.00x |
| n1→sea     |        3 |     41.64s |       Timeout | Timeout-seier |              - |
| c3→n1     |      5 |     20.86s |     80.35s |    3.85x |          3.88x |
| sea→n1    |      1 |      6.87s |      7.94s |    1.16x |          1.16x |

#### Akselerasjonsforhold per scenario

`s1_xz`: ca. 16 MiB ukomprimerbar `.tar.xz`; `s2_tar`: ca. 18 MiB komprimerbar `.tar`; `s3_small`: ca. 2000 små filer; `s4_inc_tail` / `s5_inc_mid`: legger til 64 KiB inkrement i henholdsvis slutten / midten av en eksisterende kopi.

| Kobling     | s1_xz | s2_tar | s3_small | s4_inc_tail | s5_inc_mid |
| :-------- | ----: | -----: | -------: | ----------: | ---------: |
| c1→sea    | 3.53x |  3.50x |    3.53x |       2.53x |      2.76x |
| c2→n1     | 4.37x |  2.76x |    2.97x |       4.22x |      4.60x |
| c3→sea    | 2.39x |  3.89x |    2.60x |       2.14x |      2.73x |
| local→sea | 1.33x |  6.81x |    3.02x |       1.45x |      1.10x |
| s1→n1     | 2.25x |  2.86x |    1.45x |       2.24x |      1.97x |
| c2→sea    | 3.68x |  2.51x |    2.40x |       3.09x |      2.67x |
| s1→sea    | 3.08x |  2.13x |    1.96x |       2.34x |      1.63x |
| c1→n1      | 1.82x |  2.03x |    2.21x |       1.98x |          — |
| n1→sea     | Timeout | Timeout |    Timeout |           — |          — |
| c3→n1     | 4.17x |  4.12x |    3.06x |       3.56x |      4.69x |
| sea→n1     | 1.16x |      — |        — |           — |          — |

#### Hva dataene sier

1. Høy RTT og pakketap er hovedutfordringen. Transkontinentale koblinger som c1→sea, c2→n1 og c3→n1 ligger stabilt på 2.5–4.7 ganger; i retning n1→sea oppnår rsync timeout på 30 s i alle tre scenariene, mens msync fortsatt fullfører på 13–15 s. Dette viser at én enkelt TCP-kobling allerede svikter når høy BDP kombineres med tilfeldig pakketap, mens UDP-aggregering over flere porter og BBR-lignende båndbreddeundersøkelse fortsatt klarer å drive overføringen fremover.
2. Gevinsten reduseres på koblinger med lav RTT. For inkrementelle tillegg på slutten / midt i filen gir local→sea bare 1.10–1.45 ganger, og for ukomprimerbare enkeltfiler gir sea→n1 1.16 ganger. Når RTT er lav, er rsyncs pipeline ennå ikke begrenset av RTT, mens msyncs håndtrykk, koblingsoppbygging og bekreftelse per blokk blir en fast kostnad; dette er ikke et flaskehalsproblem for gjennomstrømning, men et problem med å fordele kostnadene over små oppgaver.
3. Scenarier med små filer avhenger av katalogindeksering, ikke av linjehastighet. s3_small gir 1.45–3.53 ganger på 9 målbare koblinger, lavere enn de fleste store filer på samme koblinger; oppdeling, hashberegning og lagring av 2000 filer står for en betydelig andel. Videre optimalisering bør prioritere indekserings- og lagringspipelinen fremfor å legge til flere porter.
4. Inkrementelle scenarier er fortsatt begrenset av «først sammenlign hash». Selv når bare 64 KiB legges til, må msync fortsatt skanne hele indeksen; etter amortisering over filoverføringer på 3–7 s gir det fortsatt 1.6–3.1 ganger, men den absolutte tiden domineres allerede av indeksgjennomgangen.

#### Flaskehals og simulering

Vi injiserer 100 ms RTT og tilfeldig pakketap (1 % i hver retning) mellom to nettverksnavnerom på samme maskin med `tc netem`, og reproduserer flaskehalsen etter å ha isolert støy fra offentlig nett:

| Eksperiment                                  | Resultat                                                   | Konklusjon                            |
| :------------------------------------------- | :------------------------------------------------------- | :------------------------------------ |
| 0 % pakketap, 10 / 16 MSS                    | 1.55 s / 1.46 s                                          | 16 MSS er 6 % raskere og fortsatt 1.58 ganger raskere enn rsync |
| 0 % pakketap, 20 / 32 MSS                    | 1.41 s / 1.34 s                                          | Ren kobling er raskere, men se de to neste |
| 32 MSS + svart hull i veien                  | PMTUD-tilbakefall: 0.26 s → ca. 3 s                      | Etter å ha lagt til små bekreftelsespakker (ping) kom ned på 0.26 s |
| Over 24 MSS + 128 KiB med flere veier        | hio-testen med fire veier mislyktes                        | Små overføringer samles på én vei; over 24 MSS brukes ikke |
| 1 % pakketap, 10 / 16 / 20 MSS               | 1.64 / 1.53 / 1.50 s                                     | 16 MSS er 7 % raskere                |
| 5 % pakketap, 10 / 16 / 20 MSS               | 1.82 / 1.68 / 1.97 s                                     | 20 MSS opplever plutselige tap; 16 MSS er mest stabil |
| 0 % pakketap, rsync på samme kobling         | 2.31 s                                                   | 16 MSS er 1.58 ganger raskere        |
| 1% pakketap, rsync på samme kobling                        | 2.78 s                                                   | 16 MSS er 1.82 ganger raskere                     |
| 1% pakketap, `highspeed` / `balanced` / `smooth` | 80 / 4.9 / 3.65 Mbps                                     | Ved pakketap er bare `highspeed` brukbar           |
| 5% pakketap, 1 / 2 / 4 porter                      | 30 / 59 / 70 Mbps (4.26 / 2.14 / 1.82 s)                | 4 porter er best; 1 port er allerede langsommere enn rsync 3.64 s |
| 1% pakketap, 4 / 8 porter                          | 1.55 s / 1.62 s                                          | 8 porter gir ingen gevinst; holder på 4 porter             |
| 1% pakketap, FEC 0 / 1 / 2 paritetspakker                | 1.64 s / 3.50 s / 2.50 s; nettverksbytes 16.7 / 30.5 / 49.7 MB | FEC gir ingen stabil gevinst og blir tvert imot bremset av vindu og redundans    |

På dette grunnlaget ble to tilhørende endringer implementert:

- `PmtudState` sender aktivt en Ping som er mindre enn MTU når 3 store pakker går tapt på rad og det ikke finnes noen nyere ACK for små pakker; når en Pong mottas, merkes denne banen som «tilgjengelig for små pakker», slik at svarthullet raskt kan tilbakestilles uten å være avhengig av små pakkestrømmer fra applikasjonslaget. Før reparasjonen forsinket 32 MSS tilbakestillingen av `mixed_traffic_blackhole` fra 0.26 s til omtrent 3 s; etter reparasjonen er den tilbake på 0.26 s, og `general_loss` gjør heller ikke feilvurderinger.
- Synkroniseringssesjonen til `msync` bruker 16 MSS, mens biblioteket `mpath-core` fortsatt beholder IW10 som standard for å unngå å påvirke kallere som ikke synkroniserer. 20 MSS er raskere ved 0% pakketap (1.41 s), men forverres til 1.97 s ved 5% pakketap; 24 MSS og mer gjør at 128 KiB-overføringer presses inn på én bane. 16 MSS er henholdsvis 6%/7%/8% raskere ved 0/1/5% pakketap, og de fire banene brukes fortsatt jevnt.

FEC rulles også tilbake: Ved 1% pakketap øker 1/2 paritetspakker nettverksbyttene til 1.8/3.0 ganger, mens fullføringstiden i stedet går fra 1.64 s til 3.50/2.50 s; i gjeldende kode finnes det ikke noe stabilt bruksområde, og derfor tas den ikke med i parameteren `--fec-parity`, for å unngå feilbruk.

Endelig konklusjon: `highspeed` + 4 porter + 16 MSS er den mest stabile kombinasjonen for øyeblikket; større startvinduer gir bare fordeler på rene koblinger og forverres ved pakketap eller små overføringer over flere baner. Denne runden implementerte repeterbarhet for referansemålinger (én utrulling som kjører hele matrisen, isolasjon av feil per kobling, persistering av delresultater, gjenforsøk i rsync-daemonen) og bekreftelse av små pakker med PMTUD; FEC-parameteren tas ikke med.

#### A/B på reelle koblinger

På offentlige nettverkskoblinger ble 10 MSS- og 16 MSS-klienter kjørt vekselvis med samme 15.13 MiB ikke-komprimerbare fil; hver gruppe kjørte 5 runder, serveren holdt samme versjon, og `elapsed_ms` fra synkroniseringsmotoren ble registrert:

| Kobling   | Median for 10 MSS | Median for 16 MSS | Paret geometrisk gjennomsnitt | Seire |
| :----- | ----------: | ----------: | -----------: | ---: |
| c1→sea |     3783 ms |     3550 ms |        1.08x |  4/5 |
| c2→n1  |     1142 ms |     1091 ms |       1.035x |  4/5 |

De målte pakketapsratene på de to koblingene var henholdsvis 9–27% og 5–12%, langt høyere enn de simulerte 1%, men 16 MSS var fortsatt raskere i 4/5 runder, noe som viser at gevinsten ikke er forbeholdt rene koblinger. Hver gruppe hadde én runde med tilbakestilling, noe som skyldes jitter på det offentlige nettet, uten noen sammenhengende trend.

#### A/B for hentingsretning n1→c1 (2026-11)

For å unngå retningsskjevhet fra å bare teste `push`, ble `msync pull` og `rsync` daemon også brukt til en hentingssammenligning på de samme offentlige vertene. Serveren n1 hadde 132 MiB med data (128 MiB ikke-komprimerbar `rand.bin` + 1000 små filer på 4 KiB), og klienten c1 tømte målkatalogen og hentet på nytt i hver runde; msync brukte 4 UDP-porter, rsync brukte én TCP-forbindelse. Hver gruppe ble kjørt vekselvis i 3 runder, og medianen ble brukt; tiden inkluderer prosessoppstart og skriving til disk.

| Scenario                   | Median for msync | Median for rsync |  Akselerasjon |           Nettverksbytes for msync |
| :--------------------- | ---------: | ---------: | ----: | -----------------------: |
| Full 132 MiB           |    4846 ms |   14611 ms | 3.02x |                 138.5 MB |
| Bare 1000 små filer       |     953 ms |    9381 ms | 9.84x |                   4.2 MB |
| Eksisterende kopi, endring på 1 MiB i det eksterne systemet |    1078 ms |    9860 ms | 9.15x | 1.86 MB (gjenbrukt 132.4 MB) |

Tre observasjoner:

1. Full henting av storfilen lå stabilt på rundt 3 ganger; de tre rundene var henholdsvis 5129 / 4690 / 4846 ms, mens rsync var 13325 / 14611 / 15105 ms. Ingen enkeltrunde med avvikende verdi dominerte konklusjonen.
2. Fordelen med små filer kommer fra oppretting av forbindelser og masseindeksering: rsync-daemonen må hver runde enumerere på nytt og forhandle fil for fil, mens msync henter hele katalogtreet i én sesjon; 953 ms er allerede nær nedre grense for lokal kataloggjennomgang og 1000 `rename`-operasjoner.
3. En endring på 1 MiB overførte bare 1.86 MB med nettverksbytes, `reused_bytes=132414144`, noe som viser at CDC-gjenbruk fungerer; selv om rsync også bare overfører differanseblokker, må den fortsatt utføre rullerende kontroll av 128 MiB, og de 9.5 s brukes hovedsakelig på lokal CPU. Første runde på 1574 ms er høyere enn de to neste på 1078 / 1048 ms, noe som er kostnaden ved å gjenoppbygge blokkindeksen første gang; i stabil tilstand bør man se på de to siste rundene.

#### Reproduksjon

```bash
# Retningsmatrise for flere verter (én utrulling; mislykkede koblinger hoppes over, og delresultater beholdes)
bun msync/bench/run_matrix.js

# Énmaskins-netns-simulering: 100 ms RTT, 1 % pakketap, 4 porter
BIN=/path/to/linux/msync bash msync/bench/netns_sim.sh 100 1
```

> Ufullførte punkter: `s5_inc_mid` fra c1→n1 og `s2`–`s5` fra sea→n1 fullførtes ikke på grunn av SSH-timeout på motparten; rsync fra n1→sea ligger på nedre grense (30 s timeout). Disse manglene påvirker ikke konklusjonen om at «msync i alle målbare scenarier aldri er langsommere enn rsync».
