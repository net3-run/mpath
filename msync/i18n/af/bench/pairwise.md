### Gerigte openbare-netwerkskakels

Voer gerigte skakel-paar-toetse uit tussen openbare-netwerkshosts wat direk met mekaar verbind kan word: ontplooi elke skakel afsonderlik, en voer daarna hoogstens 5 scenario's een ná die ander uit om kasheningsverdraaiings te voorkom waar "die dieselfde masjien sowel as kliënt as bediener optree". Daar is altesaam 11 skakels en 48 geldige scenario's; ander kombinasies is weens brandmure, NAT of SSH-oortyd nie ingesluit nie.

Toetsparameters: 4-poort-UDP-aggregasie, `highspeed`-oorladingbeheer, `--no-gitignore`; die teenkant is `msync serve --once`, die klient is `msync push`. `rsync` gebruik `-a` en deel dieselfde reeds ontplofte korpusboom as `msync`. Maksimum oortydperk per enkele oordrag is 30 s; oortyd word as "oortyd-wen" aangeteken, sonder om waardes te vervals.

#### Oorsig van skakels

| Skakel      | Aantal scenario's | msync-totaal | rsync-totaal | Totale versnelling | Geometriese gemiddelde per scenario |
| :-------- | -----: | ---------: | ---------: | -------: | -------------: |
| c1→sea    |      5 |     30.09s |     95.78s |    3.18x |          3.14x |
| c2→n1     |      5 |     21.87s |     79.64s |    3.64x |          3.70x |
| c3→sea    |      5 |     30.18s |     82.54s |    2.74x |          2.69x |
| local→sea |      5 |      2.94s |      6.72s |    2.28x |          2.13x |
| s1→n1     |      5 |     19.27s |     40.81s |    2.12x |          2.10x |
| c2→sea    |      5 |     33.39s |     95.28s |    2.85x |          2.84x |
| s1→sea    |      5 |     40.37s |     89.59s |    2.22x |          2.18x |
| c1→n1     |      4 |     16.89s |     33.97s |    2.01x |          2.00x |
| n1→sea    |      3 |     41.64s |       Oortyd | Oortyd-wen |              - |
| c3→n1     |      5 |     20.86s |     80.35s |    3.85x |          3.88x |
| sea→n1    |      1 |      6.87s |      7.94s |    1.16x |          1.16x |

#### Versnellingsverhoudings per scenario

`s1_xz`: ongeveer 16 MiB onsaamperbare `.tar.xz`; `s2_tar`: ongeveer 18 MiB saamperbare `.tar`; `s3_small`: ongeveer 2000 klein lêers; `s4_inc_tail` / `s5_inc_mid`: voeg 64 KiB se stert-/middelinkrement by reeds bestaande kopieë.

| Skakel      | s1_xz | s2_tar | s3_small | s4_inc_tail | s5_inc_mid |
| :-------- | ----: | -----: | -------: | ----------: | ---------: |
| c1→sea    | 3.53x |  3.50x |    3.53x |       2.53x |      2.76x |
| c2→n1     | 4.37x |  2.76x |    2.97x |       4.22x |      4.60x |
| c3→sea    | 2.39x |  3.89x |    2.60x |       2.14x |      2.73x |
| local→sea | 1.33x |  6.81x |    3.02x |       1.45x |      1.10x |
| s1→n1     | 2.25x |  2.86x |    1.45x |       2.24x |      1.97x |
| c2→sea    | 3.68x |  2.51x |    2.40x |       3.09x |      2.67x |
| s1→sea    | 3.08x |  2.13x |    1.96x |       2.34x |      1.63x |
| c1→n1     | 1.82x |  2.03x |    2.21x |       1.98x |          — |
| n1→sea    |  Oortyd |   Oortyd |     Oortyd |           — |          — |
| c3→n1     | 4.17x |  4.12x |    3.06x |       3.56x |      4.69x |
| sea→n1    | 1.16x |      — |        — |           — |          — |

#### Wat sê die data?

1. Hoë RTT- en pakketverlies-skakels is die hoofprobleemgebiede. Oorsee-skakels soos c1→sea, c2→n1 en c3→n1 bly stabiel op 2.5–4.7 keer; in die n1→sea-rigting het alle drie rsync-scenario's binne 30 s oortyd, terwyl msync steeds binne 13–15 s voltooi, wat aantoon dat 'n enkele TCP-verbinding reeds faal wanneer hoë BDP met ewekansige pakketverlies kombineer, terwyl multi-poort-UDP-aggregasie + BBR-agtige bandbreedte-ondersoek steeds vordering maak.
2. Die voordeel van lae RTT-skakels is beperkter. Die stert-/middelinkremente van local→sea lewer slegs 1.10–1.45 keer, en die onsaamperbare enkele lêer van sea→n1 lewer 1.16 keer. Wanneer RTT laag is, is rsync se pyplyn nog nie deur RTT beperk nie; msync se handskaking, skakelopbou en bevestiging per blok word vaste kostes; dit is nie 'n deursetknelpunt nie, maar 'n amortiseringsprobleem vir klein take.
3. Klein-lêerscenario's hang van die katalogusindeks af, nie van die lynspoed nie. s3_small lewer 1.45–3.53 keer oor 9 meetbare skakels, laer as die meeste groot-lêerscenario's op dieselfde skakels; die verdeel, opsomming en individuele wegskrif van 2000 lêers neem 'n aansienlike deel van die tyd in; verdere optimalisering behoort eerder op die indeks-/wegskryfpyplyn te fokus as om nog poorte by te voeg.
4. Inkrementele scenario's word steeds deur "eerst die opsommings vergelyk" beperk. Selfs wanneer slegs 64 KiB bygevoeg word, moet msync steeds die hele indeks deursoek; ná amortisering oor groot-lêeroordragte van 3–7 sekondes lewer dit steeds 1.6–3.1 keer, maar die absolute tyd word reeds deur die indeksdeursoek gedomineer.

#### Knelpunte en simulasie

Gebruik `tc netem` om 100 ms RTT en ewekansige pakketverlies (1% in elke rigting) tussen twee netwerknamerye op dieselfde masjien in te voeg. Nadat die openbare-netwerkruis geïsoleer is, word die knelpunt gereproduseer:

| Eksperiment                                         | Resultaat                                                     | Gevolgtrekking                                  |
| :------------------------------------------- | :------------------------------------------------------- | :------------------------------------ |
| 0% pakketverlies, 10 / 16 MSS                         | 1.55 s / 1.46 s                                          | 16 MSS is 6% vinniger en steeds 1.58 keer vinniger as rsync    |
| 0% pakketverlies, 20 / 32 MSS                         | 1.41 s / 1.34 s                                          | 'n Skoon skakel is vinniger, maar sien die volgende twee            |
| 32 MSS + pad-swartgat                            | PMTUD-val terug na 0.26 s → ongeveer 3 s                               | Ná die toevoeging van klein-pakketbevestiging-pings herstel dit na 0.26 s     |
| 24 MSS of meer + 128 KiB multi-pad                 | hio se vier-pad-toets misluk                                       | Klein oordragte krimp op een pad; 24 MSS of meer word nie gebruik nie |
| 1% pakketverlies, 10 / 16 / 20 MSS                    | 1.64 / 1.53 / 1.50 s                                     | 16 MSS is 7% vinniger                          |
| 5% pakketverlies, 10 / 16 / 20 MSS                    | 1.82 / 1.68 / 1.97 s                                     | 20 MSS ervaar skielike pakketverlies; 16 MSS is die stabielste      |
| 0% pakketverlies, rsync op dieselfde skakel                        | 2.31 s                                                   | 16 MSS is 1.58 keer vinniger                     |
| 1% pakketverlies, rsync oor dieselfde skakel                        | 2.78 s                                                   | 16 MSS is 1.82 keer vinniger                     |
| 1% pakketverlies, `highspeed` / `balanced` / `smooth` | 80 / 4.9 / 3.65 Mbps                                     | Onder pakketverlies is slegs `highspeed` beskikbaar           |
| 5% pakketverlies, 1 / 2 / 4 poorte                      | 30 / 59 / 70 Mbps（4.26 / 2.14 / 1.82 s）                | 4 poorte is die beste; 1 poort is reeds stadiger as rsync se 3.64 s |
| 1% pakketverlies, 4 / 8 poorte                          | 1.55 s / 1.62 s                                          | 8 poorte lewer geen wins nie; bly by 4 poorte             |
| 1% pakketverlies, FEC 0 / 1 / 2-pariteitspakkette                | 1.64 s / 3.50 s / 2.50 s；oordraagde data 16.7 / 30.5 / 49.7 MB | FEC lewer geen bestendige wins nie; word eerder deur die venster en oorbodigheid vertraag    |

Op grond hiervan is twee ondersteunende veranderinge geïmplementeer:

- `PmtudState` stuur, wanneer 3 groot pakkette agtereenvolgens verlore gaan en daar geen onlangse kleinpakket-ACK is nie, aktief ’n Ping kleiner as die MTU; sodra ’n Pong ontvang word, word die pad as “kleinpakketbereikbaar” gemerk, sodat die swartgat vinnig kan terugval sonder om op kleinpakketverkeer op toepassingsvlak staat te maak. Voor die regstelling het 32 MSS die terugval van `mixed_traffic_blackhole` van 0.26 s na ongeveer 3 s vertraag; ná die regstelling is dit terug by 0.26 s, en `general_loss` sal ook nie verkeerd beoordeel nie.
- `msync` se sinkroniseringsessie gebruik 16 MSS; die `mpath-core`-biblioteek bly steeds by verstek op IW10 om nie-sinkroniseringsoproepe te beskerm. 20 MSS is vinniger by 0% pakketverlies（1.41 s）, maar verswak na 1.97 s by 5% pakketverlies; 24 MSS en meer laat 128 KiB-oordragte in een pad opdam. 16 MSS is onderskeidelik 6%/7%/8% vinniger by 0/1/5% pakketverlies, en die vier paaie word steeds eweredig gebruik.

FEC val ook terug: onder 1% pakketverlies vergroot 1/2 pariteitspakkette die oordraagde data tot 1.8/3.0 keer, terwyl die voltooiingstyd eerder van 1.64 s na 3.50/2.50 s verander; in die huidige kode is daar geen stabiele bruikbare gebied nie, daarom word dit nie by die `--fec-parity`-parameter ingesluit nie, om misbruik te voorkom.

Finale gevolgtrekking: `highspeed` + 4 poorte + 16 MSS is tans die stabielste kombinasie; ’n groter aanvanklike venster is slegs op skoon skakels voordelig en verswak by pakketverlies of klein oordragte oor verskeie paaie. Hierdie ronde het basislyn-herhaalbaarheid geïmplementeer（een ontplooiing om die volle matriks te laat loop, isolering van mislukte skakels per skakel, volharding van gedeeltelike resultate, herprobering van die rsync-daemon）en PMTUD-kleinpakketbevestiging, maar FEC-parameter is nie ingesluit nie.

#### Werklike skakel A/B

Op openbare skakels is dieselfde 15.13 MiB onkomprimeerbare lêer gebruik om 10 MSS- en 16 MSS-kliënte afwisselend te laat loop, 5 rondes per groep, met dieselfde bedienerweergawe; die sinkroniseringsenjin se `elapsed_ms` is geneem:

| Skakel   | 10 MSS-mediaan | 16 MSS-mediaan | Gepaarde geometriese gemiddelde | Oorwins |
| :----- | ----------: | ----------: | -----------: | ---: |
| c1→sea |     3783 ms |     3550 ms |        1.08x |  4/5 |
| c2→n1  |     1142 ms |     1091 ms |       1.035x |  4/5 |

Die twee skakels se gemete pakketverlieskoerse was onderskeidelik 9–27% en 5–12%, ver bo die gesimuleerde 1%, maar 16 MSS was steeds in 4/5 rondes vinniger, wat wys die voordeel is nie eksklusief aan skoon skakels nie. Elke groep het een terugvalronde gehad, wat aan openbare-netwerkfluktuasies toegeskryf word, sonder ’n deurlopende tendens.

#### n1→c1-aantrekrigting A/B（2026-11）

Om rigtingsvooroordeel te vermy deur slegs `push` te toets, is `msync pull` en die `rsync`-daemon ook op dieselfde paar openbare hosts vir ’n aantrekvergelyking gebruik. Bediener n1 hou 132 MiB korpus（128 MiB onkomprimeerbare `rand.bin` + 1000 klein 4 KiB-lêers）, en kliënt c1 maak elke ronde die teikengids leeg en trek dan weer; msync gebruik 4 UDP-poorte, rsync een enkele TCP-verbinding. Elke groep hardloop afwisselend 3 rondes, neem die mediaan, en die tydsberekening sluit prosesaanvang en wegskryf na skyf in.

| Situasie                   | msync-mediaan | rsync-mediaan |  Versnelling |           msync se oordraagde data |
| :--------------------- | ---------: | ---------: | ----: | -----------------------: |
| Volle 132 MiB           |    4846 ms |   14611 ms | 3.02x |                 138.5 MB |
| Slegs 1000 klein lêers       |     953 ms |    9381 ms | 9.84x |                   4.2 MB |
| Bestaande kopie, 1 MiB op afstand verander |    1078 ms |    9860 ms | 9.15x | 1.86 MB（132.4 MB hergebruik） |

Drie waarnemings:

1. Volle aantrek van groot lêers stabiliseer op ongeveer 3 keer, met die drie rondes onderskeidelik 5129 / 4690 / 4846 ms, en rsync 13325 / 14611 / 15105 ms; geen enkele ronde se uitskieter het die gevolgtrekking oorheers nie.
2. Die voordeel by klein lêers kom van verbindingsopbou en bondelindeksering: die rsync-daemon moet elke ronde weer enumereer en per lêer onderhandel; msync trek die hele gids met een sessie. 953 ms is reeds naby die ondergrens van plaaslike gidsdeurloop en 1000 `rename`-bewerkings.
3. ’n 1 MiB-inkrement stuur slegs 1.86 MB oordraagde data, `reused_bytes=132414144`, wat wys CDC-hergebruik werk; hoewel rsync ook net verskilblokke stuur, moet dit steeds ’n rollende kontrole oor 128 MiB doen, en die 9.5 s word hoofsaaklik aan plaaslike CPU bestee. Die eerste ronde se 1574 ms is hoër as die volgende twee rondes se 1078 / 1048 ms, dit is die koste om die blokindeks die eerste keer te herbou; vir ’n stabiele toestand moet na die laaste twee rondes gekyk word.

#### Reproduksie

```bash
# Gerigte matriks oor veelvuldige hosts（een ontplooiing; mislukte skakels word oorgeslaan en gedeeltelike resultate behou）
bun msync/bench/run_matrix.js

# Enkelmasjien-netns-simulasie: 100 ms RTT, 1% pakkieverlies, 4 poorte
BIN=/path/to/linux/msync bash msync/bench/netns_sim.sh 100 1
```

> Ong voltooide items: c1→n1 se `s5_inc_mid` en sea→n1 se `s2`–`s5` het nie voltooi nie weens die teenkant se SSH-time-out; n1→sea se rsync is die ondergrens van 30 s. Bogenoemde tekortkomings beïnvloed nie die gevolgtrekking dat "msync in alle meetbare scenario's nie stadiger as rsync is" nie.
