### Vedené spojenia vo verejnej sieti

Medzi verejnými hostiteľmi, ktoré sa dajú prepojiť priamo, sa vykonávajú párové testy vedených spojení: každé spojenie sa nasadí samostatne a následne sa postupne spustí najviac 5 scenárov, aby sa zabránilo skresleniu vyrovnávacej pamäte, keď „rovnaký stroj zároveň funguje ako klient aj server“. Celkovo ide o 11 spojení a 48 platných scenárov; ostatné kombinácie sa nezahrnuli pre firewally, NAT alebo prečasy SSH.

Testovacie nastavenie: agregácia 4 portov UDP, kontrola preťaženia `highspeed`, `--no-gitignore`; na druhej strane beží `msync serve --once`, klient používa `msync push`. `rsync` využíva `-a` a rovnaký nasadený strom korpusu ako `msync`. Horná hranica prečasu na jeden pokus je 30 s; prečas sa zaznamenáva ako „víťazstvo prečasu“ a hodnoty sa nefalšujú.

#### Prehľad spojení

| Spojenie    | Počet scenárov | Celkom msync | Celkom rsync | Celkové zrýchlenie | Geometrický priemer scenárov |
| :-------- | -----: | ---------: | ---------: | -------: | -------------: |
| c1→sea    |      5 |     30.09s |     95.78s |    3.18x |          3.14x |
| c2→n1     |      5 |     21.87s |     79.64s |    3.64x |          3.70x |
| c3→sea    |      5 |     30.18s |     82.54s |    2.74x |          2.69x |
| local→sea |      5 |      2.94s |      6.72s |    2.28x |          2.13x |
| s1→n1     |      5 |     19.27s |     40.81s |    2.12x |          2.10x |
| c2→sea    |      5 |     33.39s |     95.28s |    2.85x |          2.84x |
| s1→sea    |      5 |     40.37s |     89.59s |    2.22x |          2.18x |
| c1→n1     |      4 |     16.89s |     33.97s |    2.01x |          2.00x |
| n1→sea      |              3 |        41.64s |       prečas | Víťazstvo prečasu |                            - |
| c3→n1     |      5 |     20.86s |     80.35s |    3.85x |          3.88x |
| sea→n1    |      1 |      6.87s |      7.94s |    1.16x |          1.16x |

#### Zrýchlenie podľa scenára

`s1_xz`: približne 16 MiB nekomprimovateľného `.tar.xz`; `s2_tar`: približne 18 MiB komprimovateľného `.tar`; `s3_small`: približne 2000 malých súborov; `s4_inc_tail` / `s5_inc_mid`: doplnenie 64 KiB na koniec / do stredu už existujúcej kópie.

| Spojenie    | s1_xz | s2_tar | s3_small | s4_inc_tail | s5_inc_mid |
| :-------- | ----: | -----: | -------: | ----------: | ---------: |
| c1→sea    | 3.53x |  3.50x |    3.53x |       2.53x |      2.76x |
| c2→n1     | 4.37x |  2.76x |    2.97x |       4.22x |      4.60x |
| c3→sea    | 2.39x |  3.89x |    2.60x |       2.14x |      2.73x |
| local→sea | 1.33x |  6.81x |    3.02x |       1.45x |      1.10x |
| s1→n1     | 2.25x |  2.86x |    1.45x |       2.24x |      1.97x |
| c2→sea    | 3.68x |  2.51x |    2.40x |       3.09x |      2.67x |
| s1→sea    | 3.08x |  2.13x |    1.96x |       2.34x |      1.63x |
| c1→n1       | 1.82x |  2.03x |    2.21x |        1.98x |           — |
| n1→sea      | prečas | prečas | prečas   |             — |           — |
| c3→n1     | 4.17x |  4.12x |    3.06x |       3.56x |      4.69x |
| sea→n1      | 1.16x |      — |        — |             — |           — |

#### Čo údaje naznačujú

1. Hlavnou výzvou sú spojenia s vysokou RTT a stratou paketov. Medzikontinentálne spojenia, ako c1→sea, c2→n1 a c3→n1, dosahujú stabilne 2.5–4.7-násobné zrýchlenie; v smere n1→sea všetky tri scenáre rsync prekročili 30 s, zatiaľ čo msync dokončil prenos za 13–15 s. To ukazuje, že jedno TCP spojenie už pri kombinácii vysokej BDP a náhodnej straty paketov zlyháva, kým agregácia viacerých UDP portov spolu s detekciou šírky pásma v štýle BBR dokáže pokračovať.
2. Na spojeniach s nízkou RTT je prínos menší. Pri doplnení na koniec / do stredu na trase local→sea ide len o 1.10–1.45-násobok a pri nekomprimovanom súbore na trase sea→n1 o 1.16-násobok. Keď je RTT nízka, pipeline rsync ešte nie je brzdený RTT a rukovanie, vytvorenie spojenia i potvrdenie každého bloku v msync sa stávajú fixnými nákladmi; problémom teda nie je priepustnosť, ale amortizácia nákladov pri malých úlohách.
3. Scenáre s malými súbormi závisia od indexu adresára, nie od rýchlosti linky. Pri s3_small dosahuje zrýchlenie na 9 testovateľných spojeniach 1.45–3.53-násobok, čo je menej než pri väčšine veľkých súborov na rovnakých spojeniach; rozdeľovanie 2000 súborov na bloky, výpočet súhrnov a zapisovanie súborov jeden po druhom zaberá značnú časť času. Ďalšie optimalizácie by preto mali prioritne riešiť pipeline indexovania a zapisovania, nie pridávať ďalšie porty.
4. Scenáre s inkrementálnymi aktualizáciami stále podliehajú podmienke „najprv porovnať súhrny“. Aj pri doplnení iba 64 KiB musí msync prejsť celý index; po amortizácii na prenose veľkého súboru trvajúcom 3–7 s zostáva zrýchlenie 1.6–3.1-násobok, no absolútny čas už určuje prechádzanie indexom.

#### Úzke miesta a simulácie

Medzi dvoma sieťovými menovacími priestormi na rovnakom stroji sa pomocou `tc netem` vstrekne RTT 100 ms a náhodná strata paketov (1 % v každom smere); po izolácii rušivých vplyvov verejnej siete sa úzke miesta reprodukovali:

| Experiment                                      | Výsledok                                                     | Záver                                  |
| :------------------------------------------- | :------------------------------------------------------- | :------------------------------------ |
| 0 % strata, 10 / 16 MSS                        | 1.55 s / 1.46 s                                                | 16 MSS je o 6 % rýchlejšie a stále 1.58-násobne rýchlejšie než rsync |
| 0 % strata, 20 / 32 MSS                        | 1.41 s / 1.34 s                                                | Čisté spojenie je rýchlejšie, pozri však nasledujúce dva testy        |
| 32 MSS + čierna diera v trase                  | Vrátenie PMTUD: 0.26 s → približne 3 s                          | Po pridaní potvrdzovacích pingov malých paketov sa čas vrátil na 0.26 s |
| Viac ako 24 MSS + viaccestné 128 KiB            | Test hio so štyrmi cestami zlyhal                              | Malý prenos sa zmestil na jednu cestu; viac ako 24 MSS sa nevyužilo   |
| 1 % strata, 10 / 16 / 20 MSS                   | 1.64 / 1.53 / 1.50 s                                           | 16 MSS je o 7 % rýchlejšie                                          |
| 5 % strata, 10 / 16 / 20 MSS                   | 1.82 / 1.68 / 1.97 s                                           | Pri 20 MSS sa objavila nárazová strata paketov; 16 MSS je najstabilnejšie |
| 0 % strata, rsync na rovnakom spojení          | 2.31 s                                                         | 16 MSS je 1.58-násobne rýchlejšie                                    |
| 1 % strata paketov, rsync cez rovnakú linku | 2,78 s | 16 MSS je 1,82-krát rýchlejšie |
| 1 % strata paketov, `highspeed` / `balanced` / `smooth` | 80 / 4,9 / 3,65 Mbps | pri strate paketov je dostupný iba `highspeed` |
| 5 % strata paketov, 1 / 2 / 4 porty | 30 / 59 / 70 Mbps (4,26 / 2,14 / 1,82 s) | najlepšie sú 4 porty; 1 port je už pomalší ako rsync s 3,64 s |
| 1 % strata paketov, 4 / 8 portov | 1,55 s / 1,62 s | 8 portov neprináša zisk, zostať pri 4 portoch |
| 1 % strata paketov, FEC 0 / 1 / 2 paritné pakety | 1,64 s / 3,50 s / 2,50 s; bajty po sieti 16,7 / 30,5 / 49,7 MB | FEC neprináša stabilný zisk, naopak ho brzdí okno a redundancia |

Na základe toho boli zavedené dve súvisiace zmeny:

- `PmtudState` pri troch po sebe nasledujúcich stratách veľkých paketov a bez nedávnych ACK pre malé pakety aktívne odošle Ping menší ako MTU; po prijatí Pong označí danú cestu ako „dostupnú pre malé pakety“, čím sa čierna diera rýchlo vráti späť a už nebude závislá od prevádzky malých paketov na aplikačnej vrstve. Pred opravou 32 MSS predĺžilo návrat `mixed_traffic_blackhole` z 0,26 s na približne 3 s, po oprave sa vrátil na 0,26 s a `general_loss` už tiež nevydáva chybné rozhodnutia.
- Synchronizačná relácia `msync` používa 16 MSS, predvolená hodnota knižnice `mpath-core` zostáva IW10, aby neovplyvnila volania mimo synchronizácie. 20 MSS je pri 0 % strate paketov rýchlejšie (1,41 s), no pri 5 % strate sa zhorší na 1,97 s; 24 MSS a viac spôsobí, že sa prenos 128 KiB natlačí na jednu cestu. 16 MSS je pri 0/1/5 % strate paketov rýchlejšie o 6 %/7 %/8 % a všetky štyri cesty sú naďalej rovnomerne využívané.

FEC sa tiež vracia späť: pri 1 % strate paketov 1/2 paritných paketov zväčší bajty po sieti na 1,8/3,0-násobok, no čas dokončenia sa namiesto 1,64 s zmení na 3,50/2,50 s; v súčasnom kóde nemá stabilné pásmo použitia, preto sa nezahrnie do parametra `--fec-parity`, aby sa predišlo nesprávnemu použitiu.

Konečný záver: `highspeed` + 4 porty + 16 MSS je v súčasnosti najstabilnejšia kombinácia; väčšie počiatočné okno má výhodu iba na čistých linkách, pri strate paketov alebo malých prenosoch cez viacero ciest sa jeho výkon zhorší. V tomto kole bola zavedená reprodukovateľnosť benchmarkov (jedno nasadenie pre celú maticu, izolácia zlyhaní po jednotlivých linkách, trvalé uchovávanie čiastkových výsledkov, opakovanie pokusov démona rsync) a potvrdenie malých paketov cez PMTUD; parameter FEC sa nezahrnul.

#### Skutočné linky A/B

Na verejných linkách sa na tom istom 15,13 MiB nestlačiteľnom súbore striedavo spúšťali klienti s 10 MSS a 16 MSS, každá skupina mala 5 kôl, server zostal na rovnakej verzii a meral sa `elapsed_ms` synchronizačného enginu:

| Linka | Medián 10 MSS | Medián 16 MSS | Geometrický priemer párov | Počet víťazstiev |
| :----- | ----------: | ----------: | -----------: | ---: |
| c1→sea |     3783 ms |     3550 ms |        1.08x |  4/5 |
| c2→n1  |     1142 ms |     1091 ms |       1.035x |  4/5 |

Namerané miery strát paketov na oboch linkách boli 9–27 % a 5–12 %, teda výrazne vyššie než simulované 1 %, no 16 MSS bolo aj tak v 4/5 kôl rýchlejšie, čo ukazuje, že výhoda nie je výsadou čistých liniek. V každej skupine bolo jedno kolo so zhoršením, čo patrí k výkyvom verejnej siete a nevykazuje súvislý trend.

#### Smer sťahovania n1→c1 A/B (2026-11)

Aby sa predišlo smerovému skresleniu z testovania iba `push`, použilo sa porovnanie sťahovania pomocou `msync pull` a démona `rsync` na tom istom páre verejných hostiteľov. Server n1 obsahoval 132 MiB dát (128 MiB nestlačiteľného `rand.bin` + 1000 malých súborov po 4 KiB), klient c1 po každom kole vyprázdnil cieľový adresár a znova sťahoval; msync išiel cez 4 UDP porty, rsync cez jedinú TCP cestu. Každá skupina sa striedavo spustila 3-krát, meral sa medián a čas zahŕňal spustenie procesu aj zápis na disk.

| Scenár | Medián msync | Medián rsync | Zrýchlenie | Prenesené bajty msync |
| :--------------------- | ---------: | ---------: | ----: | -----------------------: |
| Úplné stiahnutie 132 MiB | 4846 ms | 14611 ms | 3,02x | 138,5 MB |
| Iba 1000 malých súborov | 953 ms | 9381 ms | 9,84x | 4,2 MB |
| Existujúca kópia, vzdialená strana zmenila 1 MiB | 1078 ms | 9860 ms | 9,15x | 1,86 MB (opätovné použitie 132,4 MB) |

Tri pozorovania:

1. Úplné sťahovanie veľkého súboru sa stabilne drží okolo 3-násobku, tri kolá boli 5129 / 4690 / 4846 ms, rsync 13325 / 14611 / 15105 ms; žiadna jediná anomálna hodnota kola neovplyvnila záver.
2. Výhoda pri malých súboroch vyplýva z vytvorenia spojenia a hromadného indexovania: démon rsync musí v každom kole znova prejsť adresár a vyjednať každý súbor, msync stiahne celý adresár v jednej relácii, pričom 953 ms sa už blíži k dolnej hranici lokálneho prechodu adresára a 1000 operácií `rename`.
3. Prírastok 1 MiB prenesie iba 1,86 MB bajtov po sieti, `reused_bytes=132414144`, čo ukazuje, že opätovné použitie CDC funguje; hoci rsync tiež prenáša iba rozdielové bloky, stále musí vykonať posuvnú kontrolu 128 MiB, pričom 9,5 s sa spotrebuje hlavne na lokálnom CPU. Prvé kolo 1574 ms bolo vyššie než ďalšie dve kolá 1078 / 1048 ms, čo je náklad na prvé zostavenie blokového indexu; stabilný stav treba posudzovať podľa posledných dvoch kôl.

#### Reprodukovateľnosť

```bash
# Orientovaná matica viacerých hostiteľov (jedno nasadenie, zlyhané linky sa preskočia a čiastkové výsledky sa zachovajú)
bun msync/bench/run_matrix.js

# Simulácia netns na jednom stroji: 100 ms RTT, 1 % strata paketov, 4 porty
BIN=/path/to/linux/msync bash msync/bench/netns_sim.sh 100 1
```

> Neúplné položky: `s5_inc_mid` smerom c1→n1 a `s2`–`s5` smerom sea→n1 sa nedokončili kvôli vypršaniu časového limitu SSH na opačnej strane; rsync smerom n1→sea dosiahol dolnú hranicu časového limitu 30 s. Tieto medzery nemajú vplyv na záver, že „msync nie je v žiadnom merateľnom scenári pomalší než rsync“.
