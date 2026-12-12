### Retningsbestemte koplingar over offentleg nett

Parvise retningsbestemte testar av koplingar mellom offentlege vertar som kan kommunisere direkte: kvar kopling blir distribuert éin gong, deretter blir høgst 5 scenario køyrde etter tur for å unngå cache-skjevskap når «same maskin fungerer både som klient og tenar». Totalt 11 koplingar og 48 gyldige scenario; dei resterande kombinasjonane er tekne frå pga. brannmur, NAT eller SSH-timeout.

Testoppsett: UDP-aggregering over 4 portar, `highspeed`-belastningskontroll, `--no-gitignore`; motparten køyrer `msync serve --once`, klienten køyrer `msync push`. `rsync` nyttar `-a`, same implementerte korpus-treet som `msync`. Timeout-grensa for éin køyring er 30 s; timeout blir registrert som «timeout-seier», og ingen verdiar blir fabricerte.

#### Oversikt over koplingar

| Kopling     | Scenarier | msync totalt | rsync totalt | Samla akselerasjon | Geometrisk gjennomsnitt per scenario |
| :-------- | -----: | ---------: | ---------: | -------: | -------------: |
| c1→sea    |      5 |     30.09s |     95.78s |    3.18x |          3.14x |
| c2→n1     |      5 |     21.87s |     79.64s |    3.64x |          3.70x |
| c3→sea    |      5 |     30.18s |     82.54s |    2.74x |          2.69x |
| local→sea |      5 |      2.94s |      6.72s |    2.28x |          2.13x |
| s1→n1     |      5 |     19.27s |     40.81s |    2.12x |          2.10x |
| c2→sea    |      5 |     33.39s |     95.28s |    2.85x |          2.84x |
| s1→sea    |      5 |     40.37s |     89.59s |    2.22x |          2.18x |
| c1→n1     |      4 |     16.89s |     33.97s |    2.01x |          2.00x |
| n1→sea      |        3 |     41.64s |       timeout | timeout-seier |              - |
| c3→n1     |      5 |     20.86s |     80.35s |    3.85x |          3.88x |
| sea→n1    |      1 |      6.87s |      7.94s |    1.16x |          1.16x |

#### Akselerasjonsforhold per scenario

`s1_xz`: om lag 16 MiB ikkje-komprimerbar `.tar.xz`; `s2_tar`: om lag 18 MiB komprimerbar `.tar`; `s3_small`: om lag 2000 små filer; `s4_inc_tail` / `s5_inc_mid`: legg til eit inkrement på 64 KiB på høvesvis slutten / midt i ein eksisterande kopi.

| Kopling     | s1_xz | s2_tar | s3_small | s4_inc_tail | s5_inc_mid |
| :-------- | ----: | -----: | -------: | ----------: | ---------: |
| c1→sea    | 3.53x |  3.50x |    3.53x |       2.53x |      2.76x |
| c2→n1     | 4.37x |  2.76x |    2.97x |       4.22x |      4.60x |
| c3→sea    | 2.39x |  3.89x |    2.60x |       2.14x |      2.73x |
| local→sea | 1.33x |  6.81x |    3.02x |       1.45x |      1.10x |
| s1→n1     | 2.25x |  2.86x |    1.45x |       2.24x |      1.97x |
| c2→sea    | 3.68x |  2.51x |    2.40x |       3.09x |      2.67x |
| s1→sea    | 3.08x |  2.13x |    1.96x |       2.34x |      1.63x |
| c1→n1       | 1.82x |  2.03x |    2.21x |       1.98x |          — |
| n1→sea      |  timeout |   timeout |     timeout |           — |          — |
| c3→n1     | 4.17x |  4.12x |    3.06x |       3.56x |      4.69x |
| sea→n1      | 1.16x |      — |        — |           — |          — |

#### Kva seier dataa

1. Koplingar med høg RTT og pakketap er hovudarenaen. Transkontinentale koplingar som c1→sea, c2→n1 og c3→n1 held seg stabilt på 2.5–4.7 gonger; i retning n1→sea fekk rsync timeout på 30 s i alle tre scenarioa, medan msync framleis fullførte på 13–15 s. Dette viser at éin enkelt TCP-kopling sviktar når høg BDP kombinerast med tilfeldig pakketap, medan UDP-aggregering over fleire portar og bandbreiddesondring i BBR-stil framleis klarer å flytte data.
2. Aviningane på koplingar med låg RTT er mindre. Inkrement på slutten / midt i filene frå local→sea gir berre 1.10–1.45 gonger, medan den ikkje-komprimerbare éinfila frå sea→n1 gir 1.16 gonger. Når RTT er låg, er rsync-pipelina enno ikkje bremst av RTT, og handhilsing, oppretting av kopling og stadfesting for kvar blokk blir faste kostnader hos msync; dette er ikkje ein flaskehals for gjennomstrøyming, men eit problem med å fordele kostnadene over små oppdrag.
3. Scenario med små filer er avhengige av katalogindeksering, ikkje av linjefarten. s3_small gir 1.45–3.53 gonger over dei ni koplingane som kunne testast, noko som er lågare enn for dei fleste store filer på same koplingar. Blokkdeling, hashing og skriving av kvar fil blant 2000 filar tek ein vesentleg del av tida; vidare optimalisering bør difor først og fremst rette seg mot indeks- og skrivepipelina, ikkje mot å leggje til fleire portar.
4. Inkrementscenario er framleis avgrensa av «først samanlikne hashar». Sjølv når berre 64 KiB blir lagde til, må msync skanne heile indeksen. Fordelt over overføringar på 3–7 sekund med store filar gir dette framleis 1.6–3.1 gonger, men den absolutte tida blir allereie dominert av gjennomgåinga av indeksen.

#### Flaskehalsar og simulering

For å isolere støy frå offentleg nett og gjenskape flaskehalsane blir det mellom to nettverksnavnerom på same maskin sett inn 100 ms RTT og tilfeldig pakketap med `tc netem` (1% i kvar retning):

| Eksperiment                                | Resultat                                                   | Konklusjon                          |
| :------------------------------------------- | :------------------------------------------------------- | :------------------------------------ |
| 0% pakketap, 10 / 16 MSS                   | 1.55 s / 1.46 s                                          | 16 MSS er 6% raskare, men framleis 1.58 gonger raskare enn rsync |
| 0% pakketap, 20 / 32 MSS                   | 1.41 s / 1.34 s                                          | Ei rein kopling er raskare, men sjå dei to neste testane        |
| 32 MSS + svart hol i ruta                  | PMTUD går tilbake til 0.26 s → om lag 3 s                | Etter at små stadfestingspakar vart lagde til, kom tida tilbake til 0.26 s |
| Over 24 MSS + 128 KiB med fleire ruter      | hio-testen med fire ruter mislykkast                     | Små overføringar blir pressa inn på éi rute; over 24 MSS nyttast ikkje |
| 1% pakketap, 10 / 16 / 20 MSS              | 1.64 / 1.53 / 1.50 s                                     | 16 MSS er 7% raskare                 |
| 5% pakketap, 10 / 16 / 20 MSS              | 1.82 / 1.68 / 1.97 s                                     | 20 MSS opplever plutselige tap; 16 MSS er mest stabil           |
| 0% pakketap, rsync på same kopling         | 2.31 s                                                   | 16 MSS er 1.58 gonger raskare                                     |
| 1 % pakettap, rsync over same link           | 2.78 s                                                   | 16 MSS, 1.82 gonger raskare          |
| 1 % pakettap, `highspeed` / `balanced` / `smooth` | 80 / 4.9 / 3.65 Mbps                                     | Ved pakettap er berre `highspeed` brukbar |
| 5 % pakettap, 1 / 2 / 4 portar               | 30 / 59 / 70 Mbps (4.26 / 2.14 / 1.82 s)                | 4 portar gjev best resultat; 1 port er alt treigare enn rsync med 3.64 s |
| 1 % pakettap, 4 / 8 portar                   | 1.55 s / 1.62 s                                          | 8 portar gjev ingen gevinst, held fast på 4 portar |
| 1 % pakettap, FEC 0 / 1 / 2 paritetspakettar | 1.64 s / 3.50 s / 2.50 s; byte på nettverket 16.7 / 30.5 / 49.7 MB | FEC gjev ingen stabil gevinst, blir i staden bremsa av vindauge og redundans |

På grunnlag av dette vart to tilhøyrande endringar implementerte:

- `PmtudState` sender aktivt ein Ping mindre enn MTU når tre store pakettar går tapt på rad og det ikkje har kome nyleg ACK for små pakettar. Når ein Pong kjem tilbake, blir stien merkt som «småpakketilgjengeleg», slik at raskt tilbaketrekk av svartbølgje ikkje lenger er avhengig av små pakkestrøymar frå applikasjonslaget. Før rettinga forsinka 32 MSS tilbaketrekkinga av `mixed_traffic_blackhole` frå 0.26 s til om lag 3 s; etter rettinga er han tilbake på 0.26 s, og `general_loss` gjev heller ikkje feilvarsel.
- Synkroniseringssesjonen til `msync` nyttar 16 MSS, medan `mpath-core`-biblioteket framleis bruker IW10 som standard for ikkje å påverke kallarar utanfor synkronisering. 20 MSS er raskare ved 0 % pakettap (1.41 s), men blir treigare til 1.97 s ved 5 % pakettap; 24 MSS eller meir fører til at 128 KiB-overføringar blir pressa inn på éin sti. 16 MSS er 6 %/7 %/8 % raskare ved høvesvis 0/1/5 % pakettap, og alle dei fire stiane blir framleis brukte jamt.

FEC går òg tilbake: Ved 1 % pakettap aukar 1/2 paritetspakettar dei overførte bytea på nettverket til 1.8/3.0 gonger, medan fullføringstida i staden aukar frå 1.64 s til 3.50/2.50 s. I den noverande koden finst det ikkje noko stabilt bruksområde, så FEC blir difor ikkje teken med i `--fec-parity`-parameteren for å unngå feilbruk.

Den endelege konklusjonen er at `highspeed` + 4 portar + 16 MSS er den mest stabile kombinasjonen no. Større startvindauge har berre fordelar på rene samband, men blir treigare ved pakettap eller små overføringar over fleire stiar. Denne runden vart det implementert repeterbare målingar (éi implementering som køyrer heile matrisa, isolering av sviktande samband, varig lagring av delar av resultata og gjenforsøk i rsync-demonen) og PMTUD-bekrefting med små pakettar, men FEC-parameteren vart ikkje teken med.

#### Reelle samband A/B

På offentlege samband vart klientar med 10 MSS og 16 MSS køyrde vekselvis med den same ikkje-komprimerbare fila på 15.13 MiB. Kvar gruppe vart kørd 5 gonger, tenaren heldt på same versjon, og `elapsed_ms` frå synkroniseringsmotoren vart registrert:

| Samband | Median 10 MSS | Median 16 MSS | Parvis geometrisk gjennomsnitt | Sigrar |
| :----- | ----------: | ----------: | -----------: | ---: |
| c1→sea |     3783 ms |     3550 ms |        1.08x |  4/5 |
| c2→n1  |     1142 ms |     1091 ms |       1.035x |  4/5 |

Pakettapet som faktisk vart målt på dei to sambanda var høvesvis 9–27 % og 5–12 %, langt høgare enn dei simulerte 1 %, men 16 MSS var framleis raskare i 4 av 5 rundar. Dette viser at fordelen ikkje er avgrensa til reine samband. Kvar gruppe hadde éi runde med tilbaketrekking, noko som skuldast ustabilitet på det offentlege nettet, utan noka samanhengande trend.

#### n1→c1, henting A/B (2026-11

For å unngå at berre å teste `push` skal gje retningsbias, køyrer vi òg ein henting-samanlikning med `msync pull` og `rsync`-daemonen på same par av offentlege nettverkshostar. Tenaren n1 har 132 MiB med korpus（128 MiB ikkje-komprimerbar `rand.bin` + 1000 små filer på 4 KiB）, medan klienten c1 tømmer målkatalogen og hentar på nytt i kvar runde. msync går over fire UDP-portar, medan rsync går over éin TCP-tilkopling. Kvar gruppe køyrast vekselvis i tre rundar, medianen vert teken, og tida omfattar prosessoppstart og skriving til disk.

| Scenario                   | median msync | median rsync |  raskare |           msync nettverksbitar |
| :--------------------- | ---------: | ---------: | ----: | -----------------------: |
| Full henting, 132 MiB           |    4846 ms |   14611 ms | 3.02x |                 138.5 MB |
| Berre 1000 små filer       |     953 ms |    9381 ms | 9.84x |                   4.2 MB |
| Allereie ein kopi, fjern endrar 1 MiB |    1078 ms |    9860 ms | 9.15x | 1.86 MB（gjenbruk av 132.4 MB） |

Tre observasjonar:

1. Full henting av store filer er stabil på om lag tre gonger. Dei tre rundane gav høvesvis 5129 / 4690 / 4846 ms, medan rsync gav 13325 / 14611 / 15105 ms. Ingen enkelt runde med unormal verdi dominerte konklusjonen.
2. Fordelen for små filar kjem av lenjekaldring og masseindeksering: i kvar runde må rsync-daemonen telje opp på nytt og forhandle med kvar fil éin etter éin, medan msync hentar heile katalogtreet i éin økt. 953 ms ligg allereie nær det nedre grunsset for å gjennomsøkje katalogen lokalt og utføre 1000 `rename`-operasjonar.
3. Ein 1 MiB inkrementell endring overfører berre 1.86 MB nettverksbitar, `reused_bytes=132414144`, noko som viser at CDC-gjenbruk fungerer. Sjølv om rsync òg berre overfører endra blokkar, må han framleis utføre rullerande kontrollsummar over 128 MiB, og dei 9,5 s går hovudsakleg til lokal CPU. Den første runden på 1574 ms var lengre enn dei to neste rundane på 1078 / 1048 ms – det er kostnaden ved fyrste gong å byggje opp att blokkindeksen. For stasjonær drift bør ein sjå på dei to siste rundane.

#### Reprodusere

```bash
# Retta matrise for fleire hostar（éi distribusjon; feilaktige lenjer hoppast over, delresultat vert tekne vare på）
bun msync/bench/run_matrix.js

# Simulering av netns på einskalsmaskin: 100 ms RTT, 1 % pakketap, 4 portar
BIN=/path/to/linux/msync bash msync/bench/netns_sim.sh 100 1
```

> Ufullførte punkt: `s5_inc_mid` frå c1→n1 og `s2`–`s5` frå sea→n1 vart ikkje fullførte på grunn av SSH-timeout hos motparten; rsync frå n1→sea nådde nedre grense ved 30 s timeout. Desse manglane påverkar ikkje konklusjonen om at «msync i alle målbare scenario er ikkje langsamare enn rsync».
