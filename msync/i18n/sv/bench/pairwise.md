### Riktade publika nätverkslänkar

Parvis testning av riktade länkar mellan direkt kopplade publika värdar: varje länk deployas oberoende en gång, därefter körs upp till 5 scenarier i tur för att undvika cacheläge-bias när "samma maskin fungerar som både klient och server". Totalt 11 länkar, 48 giltiga scenarier; övriga kombinationer exkluderas pga brandvägg, NAT eller SSH-tidöverskridning.

Testkriterier: 4-portars UDP-aggregering, `highspeed`-konträngningskontroll, `--no-gitignore`; mottagarsidan är `msync serve --once`, klientsidan är `msync push`. `rsync` använder `-a` och samma deployade korpus-träd som `msync`. Tidsgräns per körning 30 s; tidöverskridning registreras som "tidöverskr.-vinst" utan att fabricera värden.

#### Översikt av länkar

| Länk      | Antal scenarier | msync totalt | rsync totalt | Total acceleration | Geometriskt medel per scen. |
| :-------- | -----: | ---------: | ---------: | -------: | -------------: |
| c1→sea    |      5 |     30.09s |     95.78s |    3.18x |          3.14x |
| c2→n1     |      5 |     21.87s |     79.64s |    3.64x |          3.70x |
| c3→sea    |      5 |     30.18s |     82.54s |    2.74x |          2.69x |
| local→sea |      5 |      2.94s |      6.72s |    2.28x |          2.13x |
| s1→n1     |      5 |     19.27s |     40.81s |    2.12x |          2.10x |
| c2→sea    |      5 |     33.39s |     95.28s |    2.85x |          2.84x |
| s1→sea    |      5 |     40.37s |     89.59s |    2.22x |          2.18x |
| c1→n1     |      4 |     16.89s |     33.97s |    2.01x |          2.00x |
| n1→sea    |      3 |     41,64 s |       tidöverskr. | tidöverskr.-vinst |              - |
| c3→n1     |      5 |     20.86s |     80.35s |    3.85x |          3.88x |
| sea→n1    |      1 |      6.87s |      7.94s |    1.16x |          1.16x |

#### Accelerationsförhållande per scenarie

`s1_xz`: ca 16 MiB inkomprimerbart `.tar.xz`; `s2_tar`: ca 18 MiB komprimerbart `.tar`; `s3_small`: ca 2000 småfiler; `s4_inc_tail` / `s5_inc_mid`: lägger till 64 KiB svans- respektive mellanstegs-increment på befintlig kopia.

| Länk      | s1_xz | s2_tar | s3_small | s4_inc_tail | s5_inc_mid |
| :-------- | ----: | -----: | -------: | ----------: | ---------: |
| c1→sea    | 3.53x |  3.50x |    3.53x |       2.53x |      2.76x |
| c2→n1     | 4.37x |  2.76x |    2.97x |       4.22x |      4.60x |
| c3→sea    | 2.39x |  3.89x |    2.60x |       2.14x |      2.73x |
| local→sea | 1.33x |  6.81x |    3.02x |       1.45x |      1.10x |
| s1→n1     | 2.25x |  2.86x |    1.45x |       2.24x |      1.97x |
| c2→sea    | 3.68x |  2.51x |    2.40x |       3.09x |      2.67x |
| s1→sea    | 3.08x |  2.13x |    1.96x |       2.34x |      1.63x |
| c1→n1     | 1,82× |  2,03× |    2,21× |       1,98× |          — |
| n1→sea    |  tidöverskr. |   tidöverskr. |     tidöverskr. |           — |          — |
| c3→n1     | 4.17x |  4.12x |    3.06x |       3.56x |      4.69x |
| sea→n1    | 1,16× |      — |        — |           — |          — |

#### Vad datan visar

1. Länkar med hög RTT och paketförlust är huvudarenan. Kontinentövergripande länkar som c1→sea, c2→n1 och c3→n1 ligger stabilt på 2,5–4,7×; i riktning n1→sea går alla tre rsync-scenarier över 30 s-tidgränsen medan msync fortfarande slutför inom 13–15 s, vilket visar att enstaka TCP har brust vid hög BDP kombinerad med slumpmässig paketförlust, medan multipel UDP-aggregering + BBR-stil bandbreddssökning fortfarande kan avancera.
2. Fördelen på låg-RTT-länkar krymper. Svans-/mellanstegs-increment för local→sea ger bara 1,10–1,45×, inkomprimerbar enskild fil för sea→n1 1,16×. När RTT är lågt är rsyncs pipelining inte blockerad av RTT, medan msyncs handskakning, länkapbyggnad och blockvis bekräftelse blir fasta kostnader; det är inte en genomsättningsflaskhals utan ett avskrivningsproblem för små uppgifter.
3. Småfilsscenarier beror på katalogindex snarare än linjhastighet. s3_small ger 1,45–3,53× på 9 testbara länkar, lägre än de flesta storfiler på samma länk; chunkning, sammandragning och filvis diskritning för 2 000 filar tar en ansenlig andel, framtida optimering bör prioritera index-/diskritningspipelining snarare än att lägga till fler portar.
4. Increment-scenarier fortsätter att begränsas av "jämför sammandragning först". Även vid bara 64 KiB tillägg måste msync skanna hela indexet; efter avskrivning i 3–7 sekunders storfilstillförsel finns 1,6–3,1× kvar, men den absoluta tiden domineras redan av indexgenomgång.

#### Flaskhalsar och simulering

Injicera 100 ms RTT och slumpmässig paketförlust (1 % i varje riktning) mellan två nätverksnamnrum på en enhet med `tc netem`, isolera publik nätverksbrask och replikera flaskhalsen:

| Experiment                                   | Resultat                                                 | Slutsats                              |
| :------------------------------------------- | :------------------------------------------------------- | :------------------------------------ |
| 0 % paketförlust, 10 / 16 MSS                | 1,55 s / 1,46 s                                          | 16 MSS 6 % snabbare, fortfarande 1,58× snabbare än rsync |
| 0 % paketförlust, 20 / 32 MSS                | 1,41 s / 1,34 s                                          | Renare länk snabbare, men se de två nedan |
| 32 MSS + vägsvart hål                       | PMTUD-återgång 0,26 s → ca 3 s                           | Återgår till 0,26 s efter småpaket bekräftels-ping lagts till |
| 24 MSS eller mer + 128 KiB multipath         | hio fyrmultipath-test misslyckades                       | Små överföringar pressas in på en väg, 24 MSS eller mer ej i bruk |
| 1 % paketförlust, 10 / 16 / 20 MSS          | 1,64 / 1,53 / 1,50 s                                     | 16 MSS 7 % snabbare                 |
| 5 % paketförlust, 10 / 16 / 20 MSS          | 1,82 / 1,68 / 1,97 s                                     | 20 MSS visar burstförlust, 16 MSS mest stabil |
| 0 % paketförlust, rsync på samma länk        | 2,31 s                                                   | 16 MSS 1,58× snabbare           |
| 1 % paketförlust, rsync på samma länk                    | 2,78 s                                                   | 16 MSS 1,82 gånger snabbare          |
| 1 % paketförlust, `highspeed` / `balanced` / `smooth`     | 80 / 4,9 / 3,65 Mbps                                     | Endast `highspeed` är användbar vid paketförlust |
| 5 % paketförlust, 1 / 2 / 4 portar                   | 30 / 59 / 70 Mbps (4,26 / 2,14 / 1,82 s)                | 4 portar är bäst; 1 port är långsammare än rsync på 3,64 s |
| 1 % paketförlust, 4 / 8 portar                       | 1,55 s / 1,62 s                                          | Ingen förbättring vid 8 portar, behåller 4 portar |
| 1 % paketförlust, FEC 0 / 1 / 2 paritetspaket       | 1,64 s / 3,50 s / 2,50 s; nätverksbytes 16,7 / 30,5 / 49,7 MB | Inget stabilt vinst med FEC, i stället långsammare på grund av fönster och redundans |

Baserat på detta genomfördes två åtföljande ändringar:

- `PmtudState` skickar proaktivt en Ping som är mindre än MTU när tre stora paket i rad förloras utan nyliga ACK för små paket; när Pong mottas markeras vägen som "små paket nåbara", så att snabb tillbakagång vid black hole inte längre är beroende av småpakettrafik på applikationsnivå. Före fixen fördröjde 32 MSS tillbakagången i `mixed_traffic_blackhole` från 0,26 s till ca 3 s; efter fixen är den tillbaka till 0,26 s och `general_loss` ger inte längre felaktiga domar.
- `msync` s synkroniseringssession använder 16 MSS, medan standardvärdet i `mpath-core` fortfarande hålls på IW10 för att undvika att påverka icke-synkroniserande anrop. 20 MSS är snabbare vid 0 % paketförlust (1,41 s), men vid 5 % förlust förvärras det till 1,97 s; 24 MSS eller fler får en 128 KiB-överföring att tvingas in på en enda väg. 16 MSS är respektive 6/7/8 % snabbare vid 0/1/5 % paketförlust, och de fyra vägarna används fortfarande jämnt.

FEC ger samma tillbakagång: vid 1 % paketförlust förstorar 1/2 paritetspaket nätverksbyten till 1,8/3,0 gånger, och sluttiden förvärras från 1,64 s till 3,50/2,50 s; i aktuell kod finns inget stabilt tillämpningsområde, och parametern `--fec-parity` införs därför inte för att undvika felanvändning.

Slutsats: `highspeed` + 4 portar + 16 MSS är den mest stabila kombinationen för närvarande; ett större startfönster är bara fördelaktigt på rena länkar och förvärras vid paketförlust eller små överföringar på multipath. Denna omgång genomförde benchmark-reproducerbarhet (en deployment för full matris, per-länk felisolering, persistens av delresultat, rsync daemon-retry) samt PMTUD-småpaketbekräftelse, utan FEC-parametrar.

#### A/B på riktiga länkar

På publika nätverkslänkar kördes 10 MSS- respektive 16 MSS-klienter vartannat med samma 15,13 MiB-ohempressade fil, 5 omgångar per grupp med samma serverversion, och synkmotorns `elapsed_ms` togs:

| Länk   | 10 MSS median | 16 MSS median | Parat geometriskt medel | Segrar |
| :----- | ----------: | ----------: | -----------: | ---: |
| c1→sea |     3783 ms |     3550 ms |        1.08x |  4/5 |
| c2→n1  |     1142 ms |     1091 ms |       1.035x |  4/5 |

De två länkarnas faktiska paketförlust var 9–27 % respektive 5–12 %, betydligt högre än de simulerade 1 %, men 16 MSS var fortfarande snabbare i 4/5 omgångar, vilket visar att effekten inte är begränsad till rena länkar. Varje grupp hade en omgång med tillbakagång, vilket tillhör publiknätverksvariation, utan någon pågående trend.

#### n1→c1 hämtningsriktning A/B (2026-11)

För att undvika riktningsbias från att bara mäta `push` genomfördes en hämtningstest med `msync pull` och `rsync` daemon på samma par publika värdar. Servern n1 innehöll 132 MiB testdata (128 MiB ohempressade `rand.bin` + 1000 småfiler à 4 KiB), och klienten c1 tömde målkatalogen och hämtade om varje omgång; msync använde 4 UDP-portar och rsync en enda TCP. Varje grupp kördes vartannat 3 omgångar, median togs, och tidsmätningen inkluderade processstart och skrivning till disk.

| Scenario               | msync median | rsync median |  Acceleration | msync nätverksbytes |
| :--------------------- | ---------: | ---------: | ----: | -----------------------: |
| Full 132 MiB           |    4846 ms |   14611 ms | 3,02x |                 138,5 MB |
| Endast 1000 småfiler   |     953 ms |    9381 ms | 9,84x |                   4,2 MB |
| Befintlig kopia, 1 MiB ändrad på distans |    1078 ms |    9860 ms | 9,15x | 1,86 MB (132,4 MB återanvända) |

Tre iaktagelser:

1. Full hämtning av stora filer stabiliserar kring 3 gånger, tre omgångar var 5129 / 4690 / 4846 ms respektive rsync 13325 / 14611 / 15105 ms, utan att någon enskild omgångs outlier styr slutsatsen.
2. Fördelen med småfiler kommer från upprättning och samlad indexering: rsync daemon måste varje omgång om-enumera och förhandla fil för fil, medan msync hämtar hela katalogträdet i en session; 953 ms är redan nära nedgränsen för lokal katalogiteration och 1000 `rename`-anrop.
3. 1 MiB-incremental översänder endast 1,86 MB nätverksbytes, `reused_bytes=132414144`, vilket visar att CDC-återanvändning fungerar; rsync överför också bara differentierade block men kräver fortfarande rullande validering av 128 MiB, och de 9,5 s går främst åt på lokal CPU. Första omgången på 1574 ms är högre än de två senare på 1078 / 1048 ms, vilket är kostnaden för att bygga blockindex första gången; ställstillstånd bör bedömas utifrån de senare två omgångarna.

#### Reproduktion

```bash
# Riktningsmatris för flera värdar (en deployment, felaktiga länkar skippas med bevarade delresultat)
bun msync/bench/run_matrix.js

# Enskild netns-simulering: 100 ms RTT, 1 % paketförlust, 4 portar
BIN=/path/to/linux/msync bash msync/bench/netns_sim.sh 100 1
```

> Ofullständiga delar: `s5_inc_mid` från c1→n1 samt `s2`–`s5` från sea→n1 slutfördes inte på grund av SSH-timeout på motparten; rsync från n1→sea nådde 30 s-timeout och utgör ett nedre värde. Dessa luckor påverkar inte slutsatsen att "msync i alla mätbara scenarier inte är långsammare än rsync".
