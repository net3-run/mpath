### Offentlige rettede forbindelser

Udfør parvise tests af rettede forbindelser mellem offentlige værter, der kan kommunikere direkte: Hver forbindelse implementeres separat, hvorefter op til 5 scenarier køres efter tur for at undgå cachevridning, når "samme maskine både fungerer som klient og server". Der er i alt 11 forbindelser og 48 gyldige scenarier; øvrige kombinationer er ikke medtaget på grund af firewall, NAT eller SSH-timeout.

Testparametre: Aggregering af 4 UDP-porte, `highspeed`-belastningskontrol, `--no-gitignore`; modparten kører `msync serve --once`, klienten kører `msync push`. `rsync` bruger `-a` og den samme allerede implementerede korpus-træstruktur som `msync`. Den maksimale timeout for en enkelt kørsel er 30 s; en timeout registreres som "timeout-sejr", og der forfalskes ingen værdier.

#### Oversigt over forbindelser

| Forbindelse | Antal scenarier | msync i alt | rsync i alt | Samlet acceleration | Geometrisk gennemsnit pr. scenarie |
| :-------- | -----: | ---------: | ---------: | -------: | -------------: |
| c1→sea    |      5 |     30.09s |     95.78s |    3.18x |          3.14x |
| c2→n1     |      5 |     21.87s |     79.64s |    3.64x |          3.70x |
| c3→sea    |      5 |     30.18s |     82.54s |    2.74x |          2.69x |
| local→sea |      5 |      2.94s |      6.72s |    2.28x |          2.13x |
| s1→n1     |      5 |     19.27s |     40.81s |    2.12x |          2.10x |
| c2→sea    |      5 |     33.39s |     95.28s |    2.85x |          2.84x |
| s1→sea    |      5 |     40.37s |     89.59s |    2.22x |          2.18x |
| c1→n1     |      4 |     16.89s |     33.97s |    2.01x |          2.00x |
| n1→sea    |      3 |     41.64s |     Timeout | Timeout-sejr |              - |
| c3→n1     |      5 |     20.86s |     80.35s |    3.85x |          3.88x |
| sea→n1    |      1 |      6.87s |      7.94s |    1.16x |          1.16x |

#### Accelerationsfaktor pr. scenarie

`s1_xz`: ca. 16 MiB ukomprimerbar `.tar.xz`; `s2_tar`: ca. 18 MiB komprimerbar `.tar`; `s3_small`: ca. 2000 små filer; `s4_inc_tail` / `s5_inc_mid`: tilføjelse af et inkrement på 64 KiB som henholdsvis slut- / midtinkrement på en allerede eksisterende kopi.

| Forbindelse | s1_xz | s2_tar | s3_small | s4_inc_tail | s5_inc_mid |
| :-------- | ----: | -----: | -------: | ----------: | ---------: |
| c1→sea    | 3.53x |  3.50x |    3.53x |       2.53x |      2.76x |
| c2→n1     | 4.37x |  2.76x |    2.97x |       4.22x |      4.60x |
| c3→sea    | 2.39x |  3.89x |    2.60x |       2.14x |      2.73x |
| local→sea | 1.33x |  6.81x |    3.02x |       1.45x |      1.10x |
| s1→n1     | 2.25x |  2.86x |    1.45x |       2.24x |      1.97x |
| c2→sea    | 3.68x |  2.51x |    2.40x |       3.09x |      2.67x |
| s1→sea    | 3.08x |  2.13x |    1.96x |       2.34x |      1.63x |
| c1→n1     | 1.82x |  2.03x |    2.21x |       1.98x |          — |
| n1→sea    | Timeout | Timeout |  Timeout |           — |          — |
| c3→n1     | 4.17x |  4.12x |    3.06x |       3.56x |      4.69x |
| sea→n1    | 1.16x |      — |        — |           — |          — |

#### Hvad dataene viser

1. Forbindelser med høj RTT og pakketab er hovedområdet for udfordringer. Transkontinentale forbindelser som c1→sea, c2→n1 og c3→n1 ligger stabilt på 2.5–4.7 gange; i retningen n1→sea oversteg alle tre rsync-scenarier timeouten på 30 s, mens msync stadig blev færdig på 13–15 s. Det viser, at en enkelt TCP-forbindelse allerede svigter, når høj BDP kombineres med tilfældigt pakketab, mens aggregering af flere UDP-porte og BBR-lignende båndbreddeudforskning fortsat kan drive overførslen frem.
2. Gevinsterne på forbindelser med lav RTT er mindre. For slut-/midtinkrementer på local→sea er accelerationen kun 1.10–1.45 gange, og for en ukomprimeret enkeltfil på sea→n1 er den 1.16 gange. Når RTT er lav, er rsyncs pipeline endnu ikke begrænset af RTT, mens msyncs håndtryk, forbindelsesopbygning og bekræftelse af hver blok udgør faste omkostninger; det skyldes ikke en flaskehals i gennemstrømningen, men amortiseringen af omkostningerne ved små opgaver.
3. Scenarier med små filer afhænger af katalogindekset snarere end den nominelle hastighed. s3_small ligger på 1.45–3.53 gange på de 9 målelige forbindelser, hvilket er lavere end for de fleste store filer på de samme forbindelser; opdeling, hashberegning og lagring af 2000 filer udgør en betydelig andel, og fortsatte optimeringer bør primært fokusere på pipeline'en for indeks og disklagring frem for at tilføje flere porte.
4. Inkrement-scenarier er stadig begrænset af princippet "sammenlign hash først". Selv når der kun tilføjes 64 KiB, skal msync stadig scanne hele indekset; fordelt over en stor filoverførsel på 3–7 sekunder giver det stadig 1.6–3.1 gange, men den absolutte tid domineres allerede af gennemsøgningen af indekset.

#### Flaskehalse og simulering

Mellem to netværksnavnerum på samme maskine anvendes `tc netem` til at indsprøjte 100 ms RTT og tilfældigt pakketab (1 % i hver retning). Efter at have isoleret støj fra det offentlige net reproduceres flaskehalsen:

| Eksperiment                                  | Resultat                                                 | Konklusion                            |
| :------------------------------------------- | :------------------------------------------------------- | :------------------------------------ |
| 0 % pakketab, 10 / 16 MSS                    | 1.55 s / 1.46 s                                          | 16 MSS er 6 % hurtigere og stadig 1.58 gange hurtigere end rsync |
| 0 % pakketab, 20 / 32 MSS                    | 1.41 s / 1.34 s                                          | En ren forbindelse er hurtigere, men se de to nedenfor |
| 32 MSS + sort hul i stien                    | PMTUD falder tilbage fra 0.26 s → ca. 3 s               | Efter tilføjelse af små bekræftelses-pinger genoprettes tiden til 0.26 s |
| Over 24 MSS + 128 KiB med flere stier       | hio-testen med fire stier mislykkedes                    | Små overførsler samles på én sti; over 24 MSS anvendes ikke |
| 1 % pakketab, 10 / 16 / 20 MSS              | 1.64 / 1.53 / 1.50 s                                     | 16 MSS er 7 % hurtigere              |
| 5 % pakketab, 10 / 16 / 20 MSS              | 1.82 / 1.68 / 1.97 s                                     | 20 MSS oplever pludselige pakketab; 16 MSS er mest stabil |
| 0 % pakketab, rsync på samme forbindelse    | 2.31 s                                                   | 16 MSS er 1.58 gange hurtigere       |
| 1 % pakketab, rsync på samme link            | 2,78 s                                                   | 16 MSS er 1,82 gange hurtigere        |
| 1 % pakketab, `highspeed` / `balanced` / `smooth` | 80 / 4,9 / 3,65 Mbps                              | Ved pakketab kan kun `highspeed` bruges |
| 5 % pakketab, 1 / 2 / 4 porte               | 30 / 59 / 70 Mbps (4,26 / 2,14 / 1,82 s)                | 4 porte er bedst; 1 port er allerede langsommere end rsync med 3,64 s |
| 1 % pakketab, 4 / 8 porte                    | 1,55 s / 1,62 s                                          | 8 porte giver ingen gevinst; forbliver ved 4 porte |
| 1 % pakketab, FEC 0 / 1 / 2 paritetsblokke  | 1,64 s / 3,50 s / 2,50 s; netbytes 16,7 / 30,5 / 49,7 MB | FEC giver ingen stabil gevinst og bremses tværtimod af vindue og redundans |

På den baggrund blev to supplerende ændringer implementeret:

- When `PmtudState` detects three consecutive large-packet losses with no recent small-packet ACKs, it proactively sends a Ping smaller than the MTU. Upon receiving a Pong, the path is marked as "small packets reachable", so the blackhole fast-fallback no longer depends on application-layer small-packet traffic. Before the fix, 32 MSS dragged the `mixed_traffic_blackhole` fallback from 0.26 s to roughly 3 s; after the fix it returns to 0.26 s, and `general_loss` no longer produces false positives.
- Synkroniseringssessionen i `msync` bruger 16 MSS, mens `mpath-core`-biblioteket som standard fortsat anvender IW10, så ikke-synkroniserende kaldere ikke påvirkes. 20 MSS er hurtigere ved 0 % pakketab (1,41 s), men forringes til 1,97 s ved 5 % pakketab; 24 MSS eller mere får 128 KiB-overførsler til at klynge sig på én sti. 16 MSS er henholdsvis 6 %/7 %/8 % hurtigere ved 0/1/5 % pakketab, og alle fire stier udnyttes stadig jævnt.

FEC falder også tilbage: Ved 1 % pakketab øger 1/2 paritetsblokke netbytes til henholdsvis 1,8/3,0 gange, men gennemførelsestiden stiger tværtimod fra 1,64 s til 3,50/2,50 s. Der findes i den nuværende kode ingen stabelt anvendelsesinterval, og derfor medtages FEC ikke i `--fec-parity`-parameteren for at undgå misbrug.

Endelig konklusion: `highspeed` + 4 porte + 16 MSS er den mest stabile kombination i øjeblikket. Større indledende vinduer er kun fordelagtige på fejlfrie links og forringes ved pakketab eller små overførsler over multiple stier. Denne runde implementerede reproducerbarhed i benchmarks (én deployment, fuldmatrix-kørsel, fejlisolering pr. link, permanent lagring af delresultater samt gentagelsesforsøg i rsync-dæmonen) og PMTUD-bekræftelse af små pakker; FEC-parameteren medtages ikke.

#### Reelle links A/B

På offentlige links blev klienter med henholdsvis 10 MSS og 16 MSS kørt skiftevis mod samme ukomprimerbare fil på 15,13 MiB. Hver gruppe bestod af 5 kørsler, serveren holdtes på samme version, og synkroniseringsmotorens `elapsed_ms` registreredes:

| Link   | Median 10 MSS | Median 16 MSS | Parret geometrisk gennemsnit | Sejre |
| :----- | ----------: | ----------: | -----------: | ---: |
| c1→sea |     3783 ms |     3550 ms |        1.08x |  4/5 |
| c2→n1  |     1142 ms |     1091 ms |       1.035x |  4/5 |

De målte tabsrater på de to links var henholdsvis 9–27 % og 5–12 %, langt højere end de simulerede 1 %, men 16 MSS var stadig hurtigere i 4 ud af 5 kørsler, hvilket viser at gevinsten ikke er begrænset til fejlfrie links. Hver gruppe oplevede én tilbagefaldskørsel, tilskrives ustabilitet på det offentlige net, uden nogen vedvarende tendens.

#### n1→c1, hentningsretning A/B (2026-11)

For at undgå en retningsskævhed forårsaget af udelukkende `push`-måling, blev `msync pull` og `rsync`-dæmonen desuden afprøvet i en hentningssammenligning mellem samme par af offentlige værter. Serveren n1 indeholdt 132 MiB korpus (128 MiB ukomprimerbar `rand.bin` + 1000 små filer på 4 KiB). Klienten c1 slettede målmappen og hentede alt på ny i hver kørsel; msync anvendte 4 UDP-porte, mens rsync anvendte én enkelt TCP-forbindelse. Hver gruppe blev kørt skiftevis 3 gange, og medianen blev taget; tidtagningen omfattede procesopstart og disklagring.

| Scenario               | Median msync | Median rsync |  Hastighedsforøgelse |           Netbytes for msync |
| :--------------------- | ---------: | ---------: | ----: | -----------------------: |
| Fuld hentning af 132 MiB |    4846 ms |   14611 ms | 3,02x |                 138,5 MB |
| Kun 1000 små filer     |     953 ms |    9381 ms | 9,84x |                   4,2 MB |
| Eksisterende kopi, fjernside ændrer 1 MiB |    1078 ms |    9860 ms | 9,15x | 1,86 MB (genbrug af 132,4 MB) |

Tre observationer:

1. Hentning af den fulde store fil ligger stabilt omkring 3 gange hurtigere; de tre kørsler gav henholdsvis 5129 / 4690 / 4846 ms, mens rsync gav 13325 / 14611 / 15105 ms. Ingen enkelt kørsel med et unormalt resultat dominerede konklusionen.
2. Fordelen ved små filer skyldes forbindelsesopbygning og batch-indeksering: rsync-dæmonen skal i hver kørsel enumerere forfra og forhandle hver enkelt fil, mens msync henter hele katalogtræet i én session. De 953 ms ligger allerede tæt på bundgrænsen for lokal kataloggennemgang og 1000 `rename`-kald.
3. En inkrementel ændring på 1 MiB overfører kun 1,86 MB netbytes; `reused_bytes=132414144` viser, at CDC-genbrug virker. Selvom rsync også kun overfører de ændrede blokke, skal den stadig udføre rullende kontrolsumberegninger på 128 MiB, og de 9,5 s bruges hovedsageligt på lokal CPU. Den første kørsel på 1574 ms var længere end de to efterfølgende på 1078 / 1048 ms, hvilket skyldes omkostningen ved at opbygge blokindekset første gang; den stabile tilstand bør vurderes ud fra de to sidste kørsler.

#### Reproduktion

```bash
# Retningsbestemt matrix med flere værter (én deployment; fejlede links springes over, og delresultater gemmes)
bun msync/bench/run_matrix.js

# Enkelt netns-simulering: 100 ms RTT, 1 % pakketab, 4 porte
BIN=/path/to/linux/msync bash msync/bench/netns_sim.sh 100 1
```

> Uafsluttede punkter: `s5_inc_mid` fra c1→n1 samt `s2`–`s5` fra sea→n1 blev ikke kørt færdigt på grund af SSH-timeout på modparten; rsync fra n1→sea er en nedre grænse ved 30 s timeout. Ovenstående mangler påvirker ikke konklusionen om, at "msync i alle målbare scenarier ikke er langsommere end rsync".
