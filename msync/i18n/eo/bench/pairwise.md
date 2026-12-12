### Publika reta direkta ligilo

Inter rekte konekteblaj publikretaj maŝinoj oni faras parajn testojn de laŭdirektaj ligiloj: ĉiu ligilo estas unufoje starigita sendepende, poste oni sinsekve rulas ĝis 5 scenarojn por eviti kaŝmemorajn distordojn, kiam "la sama maŝino samtempe funkcias kiel kliento kaj servilo". Entute estas 11 ligiloj kaj 48 validaj scenaroj; la ceteraj kombinoj ne estis inkluzivitaj pro fajromuroj, NAT aŭ SSH-tempoŝutoj.

Testkondiĉoj: UDP-agregado per 4 havenoj, `highspeed`-kongestia regado kaj `--no-gitignore`; la kontraŭa flanko uzas `msync serve --once`, kaj la kliento uzas `msync push`. `rsync` uzas `-a` kaj la saman jam starigitan korpusan arbon kiel `msync`. La maksimuma tempoŝuto por unu provo estas 30 s; tempoŝuto estas registrita kiel "viko per tempoŝuto", kaj neniu valoro estas falsita.

#### Superrigardo de la ligiloj

| Ligilo      | N-ro da scenaroj | Sumo de msync | Sumo de rsync | Totala akcelo | Geometria averaĝo laŭ scenaroj |
| :-------- | -----: | ---------: | ---------: | -------: | -------------: |
| c1→sea    |      5 |     30.09s |     95.78s |    3.18x |          3.14x |
| c2→n1     |      5 |     21.87s |     79.64s |    3.64x |          3.70x |
| c3→sea    |      5 |     30.18s |     82.54s |    2.74x |          2.69x |
| local→sea |      5 |      2.94s |      6.72s |    2.28x |          2.13x |
| s1→n1     |      5 |     19.27s |     40.81s |    2.12x |          2.10x |
| c2→sea    |      5 |     33.39s |     95.28s |    2.85x |          2.84x |
| s1→sea    |      5 |     40.37s |     89.59s |    2.22x |          2.18x |
| c1→n1     |      4 |     16.89s |     33.97s |    2.01x |          2.00x |
| n1→sea    |      3 |     41.64s |       tempoŝuto | Viko per tempoŝuto |              - |
| c3→n1     |      5 |     20.86s |     80.35s |    3.85x |          3.88x |
| sea→n1    |      1 |      6.87s |      7.94s |    1.16x |          1.16x |

#### Akcelproporcioj laŭ scenaroj

`s1_xz`: proksimume 16 MiB da nekomprimebla `.tar.xz`; `s2_tar`: proksimume 18 MiB da komprimebla `.tar`; `s3_small`: proksimume 2000 malgrandaj dosieroj; `s4_inc_tail` / `s5_inc_mid`: aldono de 64 KiB ĉe la fino / meze al jam ekzistantaj kopioj.

| Ligilo      | s1_xz | s2_tar | s3_small | s4_inc_tail | s5_inc_mid |
| :-------- | ----: | -----: | -------: | ----------: | ---------: |
| c1→sea    | 3.53x |  3.50x |    3.53x |       2.53x |      2.76x |
| c2→n1     | 4.37x |  2.76x |    2.97x |       4.22x |      4.60x |
| c3→sea    | 2.39x |  3.89x |    2.60x |       2.14x |      2.73x |
| local→sea | 1.33x |  6.81x |    3.02x |       1.45x |      1.10x |
| s1→n1     | 2.25x |  2.86x |    1.45x |       2.24x |      1.97x |
| c2→sea    | 3.68x |  2.51x |    2.40x |       3.09x |      2.67x |
| s1→sea    | 3.08x |  2.13x |    1.96x |       2.34x |      1.63x |
| c1→n1     | 1.82x |  2.03x |    2.21x |       1.98x |          — |
| n1→sea    |  tempoŝuto |   tempoŝuto |     tempoŝuto |           — |          — |
| c3→n1     | 4.17x |  4.12x |    3.06x |       3.56x |      4.69x |
| sea→n1    | 1.16x |      — |        — |           — |          — |

#### Kion montras la datumoj?

1. Ligiloj kun alta RTT kaj perdo de paketoj estas la ĉefa batalkampo. Transkontinentaj ligiloj kiel c1→sea, c2→n1 kaj c3→n1 stabilas je 2.5–4.7-obla akcelo; en la direkto n1→sea ĉiuj tri scenaroj de rsync atingis la 30 s-tempoŝuton, dum msync ankoraŭ finis en 13–15 s. Tio montras, ke unuopa TCP jam ne funkcias sub la kombino de alta BDP kaj hazarda perdo de paketoj, dum UDP-agregado per pluraj havenoj + BBR-stila bandlarĝa sondado ankoraŭ povas progresi.
2. La profito malpliiĝas ĉe ligiloj kun malalta RTT. Ĉe local→sea la fino- kaj mezaĵaj aldonoj donas nur 1.10–1.45-oblan akcelon, kaj ĉe sea→n1 la nekomprimebla unu-dosiera scenaro donas 1.16-oblan. Kiam RTT estas malalta, la pipeline de rsync ankoraŭ ne estas blokita de RTT; la saluto, ligilstarigo kaj konfirmado po bloko de msync fariĝas fiksaj kostoj. Tio ne estas trapasflua ŝtopiĝo, sed problemo de amortizado ĉe malgrandaj taskoj.
3. La scenaro kun malgrandaj dosieroj dependas pli de la kataloga indekso ol de la linirapideco. Ĉe s3_small, sur 9 testeblaj ligiloj, la akcelo estas 1.45–3.53-obla, malpli ol ĉe plej multaj grandaj dosieroj sur la samaj ligiloj. La divido en blokojn, resumo kaj po-dosiera konservado de 2000 dosieroj okupas rimarkindan parton de la tempo; plua optimumigo devus unue koncentriĝi pri la indekso kaj konservada pipeline, anstataŭ aldoni pli da havenoj.
4. La scenaroj kun aldonoj ankoraŭ estas limigitaj de la "unue komparu resumojn"-regulo. Kvankam oni aldonas nur 64 KiB, msync ankoraŭ devas skani la tutan indekson; post amortizado sur granddosieraj transdonoj daŭrantaj 3–7 s, la akcelo restas 1.6–3.1-obla, sed la absoluta tempo jam estas dominata de la traversado de la indekso.

#### Ŝtopiĝoj kaj simulado

Inter du retaj nomspacoj sur la sama maŝino oni uzas `tc netem` por enmeti 100 ms da RTT kaj hazardan perdon de paketoj (1% en ĉiu direkto). Post izolo de la publika reta bruo, oni reproduktis la ŝtopiĝojn:

| Eksperimento                                         | Rezulto                                                     | Konkludo                                  |
| :------------------------------------------- | :------------------------------------------------------- | :------------------------------------ |
| 0% perdo, 10 / 16 MSS                         | 1.55 s / 1.46 s                                          | 16 MSS estas 6% pli rapida kaj ankoraŭ 1.58-obla pli rapida ol rsync    |
| 0% perdo, 20 / 32 MSS                         | 1.41 s / 1.34 s                                          | Senpera ligilo estas pli rapida, sed vidu la du sekvajn provojn            |
| 32 MSS + nigra truo en la vojo                            | PMTUD-reduktado: 0.26 s → proksimume 3 s                               | Post aldono de malgrandpaketa konfirma ping-o, la tempo revenis al 0.26 s     |
| Super 24 MSS + 128 KiB per pluraj vojoj                 | La kvarvoja testo de hio malsukcesis                                       | Malgrandaj transdonoj amasiĝas sur unu vojo; super 24 MSS pluraj vojoj ne estas uzataj |
| 1% perdo, 10 / 16 / 20 MSS                    | 1.64 / 1.53 / 1.50 s                                     | 16 MSS estas 7% pli rapida                          |
| 5% perdo, 10 / 16 / 20 MSS                    | 1.82 / 1.68 / 1.97 s                                     | Ĉe 20 MSS aperas subitaj perdoj; 16 MSS estas la plej stabila      |
| 0% perdo, rsync sur la sama ligilo                        | 2.31 s                                                   | 16 MSS estas 1.58-obla pli rapida                     |
| 1% da paketperdo, rsync sur la sama ligilo                        | 2.78 s                                                   | 16 MSS estas 1.82-oble pli rapida                     |
| 1% da paketperdo, `highspeed` / `balanced` / `smooth` | 80 / 4.9 / 3.65 Mbps                                     | Sub paketperdo nur `highspeed` estas uzebla           |
| 5% da paketperdo, 1 / 2 / 4 havenoj                      | 30 / 59 / 70 Mbps（4.26 / 2.14 / 1.82 s）                | 4 havenoj estas optimumaj; 1 haveno jam estas pli malrapida ol rsync je 3.64 s |
| 1% da paketperdo, 4 / 8 havenoj                          | 1.55 s / 1.62 s                                          | 8 havenoj ne donas gajnon; resti ĉe 4 havenoj             |
| 1% da paketperdo, FEC 0 / 1 / 2 paritaj paketoj                | 1.64 s / 3.50 s / 2.50 s；surretaj bajtoj 16.7 / 30.5 / 49.7 MB | FEC ne donas stabilan profiton, sed estas malrapidigata de fenestro kaj redundo    |

Surbaze de tio, oni efektivigis du akompanajn ŝanĝojn:

- `PmtudState`, kiam 3 sinsekvaj grandaj paketoj perdiĝas kaj mankas lastatempa ACK por malgrandaj paketoj, aktive sendas Ping-paketon malpli grandan ol MTU; post ricevo de Pong, ĝi markas la vojon kiel “malgrandaj paketoj atingeblaj”, por ke la nigra truo rapide retroiru sen plu dependi de malgrandpaketa trafiko en la aplika tavolo. Antaŭ la riparo, 32 MSS plilongigis la retroiron de `mixed_traffic_blackhole` de 0.26 s ĝis proksimume 3 s; post la riparo ĝi revenis al 0.26 s, kaj `general_loss` ankaŭ ne erarjuĝas.
- La sinkroniga sesio de `msync` uzas 16 MSS; la biblioteko `mpath-core` defaŭlte restas ĉe IW10, por ne influi nesinkronigajn alvokantojn. 20 MSS estas pli rapida je 0% da paketperdo（1.41 s）, sed malboniĝas al 1.97 s je 5% da paketperdo; 24 MSS aŭ pli igas 128 KiB da transsendo amasiĝi sur unu vojo. 16 MSS estas respektive 6%/7%/8% pli rapida je 0/1/5% da paketperdo, kaj la kvar vojoj restas egale uzataj.

FEC ankaŭ estas retirita: je 1% da paketperdo, 1/2 paritaj paketoj pligrandigas la surretajn bajtojn al 1.8/3.0 fojoj, sed la kompletiga tempo kontraŭe ŝanĝiĝas de 1.64 s al 3.50/2.50 s; en la nuna kodo ĝi ne havas stabilan uzeblan intervalon, do ĝi ne estas inkluzivita en la parametron `--fec-parity`, por eviti misuzon.

Fina konkludo: `highspeed` + 4 havenoj + 16 MSS estas la nuntempe plej stabila kombino; pli granda komenca fenestro superas nur sur senperdaj ligiloj, sed malboniĝas ĉe paketperdo aŭ plurvoja malgranda transsendo. Ĉi tiu rondo efektivigis reprodukteblecon de la referencaj mezuroj（unufoja deplojo por ruli la plenan matricon, izolado de malsukceso laŭ ligilo, persistigo de partaj rezultoj, reprovoj de la rsync-daemono）kaj konfirmon de malgrandaj paketoj per PMTUD, sed ne inkluzivis la parametron FEC.

#### A/B sur realaj ligiloj

Sur publikaj retligiloj, oni alterne rulis klientojn kun 10 MSS kaj 16 MSS per la sama nekomprimebla dosiero de 15.13 MiB; ĉiu grupo havis 5 rondojn, la servilo restis ĉe la sama versio, kaj oni prenis `elapsed_ms` de la sinkroniga motoro:

| Ligilo   | Mediano de 10 MSS | Mediano de 16 MSS | Para geometria mezumo | Venkoj |
| :----- | ----------: | ----------: | -----------: | ---: |
| c1→sea |     3783 ms |     3550 ms |        1.08x |  4/5 |
| c2→n1  |     1142 ms |     1091 ms |       1.035x |  4/5 |

La mezuritaj paketperdaj indicoj de la du ligiloj estis respektive 9–27% kaj 5–12%, multe pli altaj ol la simulita 1%, sed 16 MSS ankoraŭ estis pli rapida en 4/5 rondoj, kio montras, ke la profito ne estas ekskluziva al senperdaj ligiloj. Ĉiu grupo havis unu rondon de malboniĝo, kio apartenas al publika-reta ĵitero, sen kontinua tendenco.

#### A/B pri elŝuta direkto n1→c1（2026-11）

Por eviti direkta biaso pro testado nur de `push`, oni ankaŭ faris elŝutan komparon per `msync pull` kaj la `rsync`-daemono sur la sama paro da publikaj gastigantoj. La servilo n1 tenis 132 MiB da korpuso（128 MiB da nekomprimebla `rand.bin` + 1000 malgrandaj dosieroj po 4 KiB）; la kliento c1 ĉiuronde malplenigis la celan dosierujon kaj denove elŝutis; msync uzis 4 UDP-havenojn, rsync uzis unu TCP-ligon. En ĉiu grupo oni alterne rulis 3 rondojn kaj prenis la medianon; la tempomezuro inkluzivis procesan starton kaj diskoskrivon.

| Scenaro                   | Mediano de msync | Mediano de rsync |  Akcelo |           Surretaj bajtoj de msync |
| :--------------------- | ---------: | ---------: | ----: | -----------------------: |
| Plena 132 MiB           |    4846 ms |   14611 ms | 3.02x |                 138.5 MB |
| Nur 1000 malgrandaj dosieroj       |     953 ms |    9381 ms | 9.84x |                   4.2 MB |
| Ekzistas kopio, 1 MiB ŝanĝita fore |    1078 ms |    9860 ms | 9.15x | 1.86 MB（reuzante 132.4 MB） |

Tri observoj:

1. Plena elŝuto de granda dosiero stabiliĝas ĉirkaŭ 3-obla; la tri rondoj estis respektive 5129 / 4690 / 4846 ms, dum rsync estis 13325 / 14611 / 15105 ms, kaj neniu unuronda ekstremvaloro dominis la konkludon.
2. La avantaĝo ĉe malgrandaj dosieroj venas de ligestablo kaj amasa indeksado: la rsync-daemono ĉiuronde devas reenumeracii kaj intertrakti dosieron post dosiero, dum msync elŝutas la tutan dosierujan arbon per unu sesio; 953 ms jam proksimas al la malsupra limo de loka dosieruja trairado kaj 1000 `rename`-oj.
3. La 1 MiB da pliigo transsendis nur 1.86 MB da surretaj bajtoj, kun `reused_bytes=132414144`, kio montras, ke la reuzo de CDC funkcias; kvankam rsync ankaŭ transsendas nur la malsamajn blokojn, ĝi ankoraŭ devas fari rulan kontrolsumon por 128 MiB, kaj 9.5 s estas ĉefe elspezataj de la loka CPU. La unua rondo daŭris 1574 ms, pli ol la du postaj 1078 / 1048 ms, pro la kosto de la unua rekonstruo de la blokindekso; en stabila stato oni rigardu la du lastajn rondojn.

#### Reproduktado

```bash
# Plurhosta direktita matrico（unufoja deplojo; malsukcesintaj ligiloj estas preterlasataj kaj partaj rezultoj konservataj）
bun msync/bench/run_matrix.js

# Unu-ilda netns-simulado: 100 ms RTT, 1 % perdo de paketoj, 4 havenoj
BIN=/path/to/linux/msync bash msync/bench/netns_sim.sh 100 1
```

> Neplenumitaj punktoj: `s5_inc_mid` de c1→n1 kaj `s2`–`s5` de sea→n1 ne finiĝis pro SSH-tempolimo ĉe la kontraŭa flanko; la rsync de n1→sea estas malsupra limo ĉe 30 s-a tempolimo. Tiuj mankoj ne influas la konkludon, ke "msync en ĉiuj mezureblaj scenaroj neniam estas pli malrapida ol rsync".
