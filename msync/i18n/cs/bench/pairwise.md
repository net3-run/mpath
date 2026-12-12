### Směrované linky veřejné sítě

Mezi přímo propojitelnými hostiteli ve veřejné síti se provádějí dvojité směrované testy: každá linka se nasadí samostatně a poté se postupně spustí až 5 scénářů, aby se zabránilo chybovosti mezipaměti způsobené tím, že „stejný stroj funguje současně jako klient i server“. Celkem jde o 11 linek a 48 platných scénářů; ostatní kombinace nebyly zahrnuty kvůli firewallům, NATu nebo překročení časového limitu SSH.

Testovací nastavení: agregace 4 UDP portů, řízení přetížení `highspeed`, `--no-gitignore`; protistrana používá `msync serve --once`, klient `msync push`. `rsync` používá `-a` a se `msync` sdílí stejný již nasazený strom dat. Maximální časový limit jednoho běhu je 30 s; překročení se zaznamenává jako „výhra překročením času“, žádné hodnoty se nefalšují.

#### Přehled linek

| Linka       | Počet scénářů | Celkem msync | Celkem rsync | Celkové zrychlení | Geometrický průměr scénářů |
| :-------- | -----: | ---------: | ---------: | -------: | -------------: |
| c1→sea    |      5 |     30.09s |     95.78s |    3.18x |          3.14x |
| c2→n1     |      5 |     21.87s |     79.64s |    3.64x |          3.70x |
| c3→sea    |      5 |     30.18s |     82.54s |    2.74x |          2.69x |
| local→sea |      5 |      2.94s |      6.72s |    2.28x |          2.13x |
| s1→n1     |      5 |     19.27s |     40.81s |    2.12x |          2.10x |
| c2→sea    |      5 |     33.39s |     95.28s |    2.85x |          2.84x |
| s1→sea    |      5 |     40.37s |     89.59s |    2.22x |          2.18x |
| c1→n1     |      4 |     16.89s |     33.97s |    2.01x |          2.00x |
| n1→sea      |            3 |        41.64s |       překročení | Výhra překročením času |              - |
| c3→n1     |      5 |     20.86s |     80.35s |    3.85x |          3.88x |
| sea→n1    |      1 |      6.87s |      7.94s |    1.16x |          1.16x |

#### Zrychlení podle scénáře

`s1_xz`: přibližně 16 MiB nekomprimovatelného `.tar.xz`; `s2_tar`: přibližně 18 MiB komprimovatelného `.tar`; `s3_small`: přibližně 2000 malých souborů; `s4_inc_tail` / `s5_inc_mid`: doplnění 64 KiB na konec / do středu již existující kopie.

| Linka       | s1_xz | s2_tar | s3_small | s4_inc_tail | s5_inc_mid |
| :-------- | ----: | -----: | -------: | ----------: | ---------: |
| c1→sea    | 3.53x |  3.50x |    3.53x |       2.53x |      2.76x |
| c2→n1     | 4.37x |  2.76x |    2.97x |       4.22x |      4.60x |
| c3→sea    | 2.39x |  3.89x |    2.60x |       2.14x |      2.73x |
| local→sea | 1.33x |  6.81x |    3.02x |       1.45x |      1.10x |
| s1→n1     | 2.25x |  2.86x |    1.45x |       2.24x |      1.97x |
| c2→sea    | 3.68x |  2.51x |    2.40x |       3.09x |      2.67x |
| s1→sea    | 3.08x |  2.13x |    1.96x |       2.34x |      1.63x |
| c1→n1       | 1.82x |  2.03x |    2.21x |       1.98x |          — |
| n1→sea      |  překročení |   překročení |     překročení |           — |          — |
| c3→n1     | 4.17x |  4.12x |    3.06x |       3.56x |      4.69x |
| sea→n1      | 1.16x |      — |        — |           — |          — |

#### Co data ukazují

1. Linky s vysokou RTT a ztrátou paketů představují hlavní výzvu. Mezikontinentální linky jako c1→sea, c2→n1 a c3→n1 dosahují stabilního zrychlení 2.5–4.7×; ve směru n1→sea všechny tři scénáře rsync překročily 30 s, zatímco msync je dokončil za 13–15 s. To ukazuje, že při současném vysokém BDP a náhodné ztrátě paketů již jedno TCP selhává, zatímco agregace více UDP portů spolu s detekcí šířky pásma ve stylu BBR dokáže pokračovat.
2. U linek s nízkou RTT jsou přínosy menší. U přírůstků na konec/střed na lince local→sea činí zrychlení pouze 1.10–1.45× a u nekomprimovatelného jednoho souboru na lince sea→n1 1.16×. Při nízké RTT ještě není pipeline rsync omezena RTT, takže handshake, navázání spojení a potvrzování jednotlivých bloků u msync představují pevné náklady; nejde o problém propustnosti, ale o amortizaci nákladů u malých úloh.
3. U scénářů s malými soubory rozhoduje index adresáře, nikoli lineární rychlost. U s3_small činí zrychlení na 9 testovatelných linkách 1.45–3.53×, což je méně než u většiny velkých souborů na stejných linkách; rozdělení 2000 souborů na bloky, výpočet souhrnných hodnot a jejich zápis po jednotlivých souborech zabírají značnou část času. Další optimalizace by proto měla upřednostnit pipeline indexování a zápisu před přidáváním dalších portů.
4. Přírůstkové scénáře stále omezuje nutnost „nejprve porovnat souhrnné hodnoty“. I když se doplňuje pouze 64 KiB, msync musí stále projít celý index; po amortizaci do přenosu velkého souboru trvajícího 3–7 s sice zůstává zrychlení 1.6–3.1×, avšak absolutní dobu již určuje procházení indexu.

#### Úzká místa a simulace

Mezi dvěma síťovými namespace na jednom stroji se pomocí `tc netem` simuluje RTT 100 ms a náhodná ztráta paketů (1 % v každém směru), čímž se izoluje rušení veřejné sítě a reprodukuje úzké místo:

| Experiment                                  | Výsledek                                                   | Závěr                                  |
| :------------------------------------------- | :------------------------------------------------------- | :------------------------------------ |
| 0 % ztrát, 10 / 16 MSS                       | 1.55 s / 1.46 s                                          | 16 MSS je o 6 % rychlejší, stále 1.58× rychlejší než rsync    |
| 0 % ztrát, 20 / 32 MSS                       | 1.41 s / 1.34 s                                          | Čistá linka je rychlejší, viz níže dva případy            |
| 32 MSS + černá díra v cestě                  | Vracení PMTUD: 0.26 s → přibližně 3 s                    | Po přidání potvrzovacích pingů malých paketů se čas obnovil na 0.26 s     |
| Více než 24 MSS + 128 KiB přes více cest    | Test hio se čtyřmi cestami selhal                          | Malý přenos se nacpal na jednu cestu; více než 24 MSS se nepoužilo |
| 1 % ztrát, 10 / 16 / 20 MSS                  | 1.64 / 1.53 / 1.50 s                                     | 16 MSS je o 7 % rychlejší                          |
| 5 % ztrát, 10 / 16 / 20 MSS                  | 1.82 / 1.68 / 1.97 s                                     | U 20 MSS dochází k nárazovým ztrátám, 16 MSS je nejstabilnější      |
| 0 % ztrát, rsync na stejné lince             | 2.31 s                                                   | 16 MSS je 1.58× rychlejší                     |
| 1% ztráta paketů, rsync na stejné trase                        | 2,78 s                                                   | 16 MSS je 1,82× rychlejší                     |
| 1% ztráta paketů, `highspeed` / `balanced` / `smooth` | 80 / 4,9 / 3,65 Mbps                                     | Při ztrátě paketů je dostupný pouze `highspeed`           |
| 5% ztráta paketů, 1 / 2 / 4 porty                      | 30 / 59 / 70 Mbps (4,26 / 2,14 / 1,82 s)                | 4 porty jsou optimální; 1 port je již pomalejší než rsync 3,64 s |
| 1% ztráta paketů, 4 / 8 portů                          | 1,55 s / 1,62 s                                          | 8 portů nepřináší zisk, zůstávají 4 porty             |
| 1% ztráta paketů, FEC 0 / 1 / 2 parity pakety                | 1,64 s / 3,50 s / 2,50 s; přenesená data 16,7 / 30,5 / 49,7 MB | FEC nepřináší stabilní zisk, naopak jej zpomaluje okno a redundance    |

Na základě toho byly zavedeny dvě související úpravy:

- `PmtudState` při třech po sobě jdoucích ztrátách velkých paketů a bez nedávného ACK pro malé pakety aktivně odešle Ping menší než MTU; po obdržení Pong označí danou trasu jako „malé pakety dostupné“, takže černá díra rychle přejde zpět a již nebude záviset na provozu malých paketů na aplikační vrstvě. Před opravou 32 MSS prodloužilo návrat `mixed_traffic_blackhole` z 0,26 s na přibližně 3 s, po opravě se vrátilo na 0,26 s a `general_loss` již nebude vydávat chybné varování.
- Synchronizační relace `msync` používá 16 MSS, zatímco knihovna `mpath-core` standardně nadále používá IW10, aby neovlivňovala nesynchronizační volající. 20 MSS je při 0% ztrátě rychlejší (1,41 s), ale při 5% ztrátě se výkon zhorší na 1,97 s; 24 MSS a více způsobí, že se přenos 128 KiB seskupí do jediné trasy. 16 MSS je při 0/1/5% ztrátě rychlejší o 6%/7%/8% a čtyři trasy jsou nadále rovnoměrně využívány.

FEC se rovněž vrací k původnímu chování: při 1% ztrátě paketů zvýší 1/2 parity pakety přenesená data na 1,8/3,0násobek, ale doba dokončení se namísto 1,64 s prodlouží na 3,50/2,50 s; v aktuálním kódu pro něj neexistuje stabilní použitelný rozsah, a proto nebude zahrnut do parametru `--fec-parity`, aby nedošlo k nesprávnému použití.

Konečný závěr: `highspeed` + 4 porty + 16 MSS je v současnosti nejstabilnější kombinace; větší počáteční okno vyniká pouze na čistých trasách, ale při ztrátě paketů nebo malých přenosech přes více tras se jeho výkon zhorší. V tomto kole byla zajištěna reprodukovatelnost benchmarků (jedno nasazení pro spuštění celé matice, izolace selhání jednotlivých tras, trvalé uložení části výsledků a opětovné pokusy démona rsync) a potvrzování malých paketů pomocí PMTUD; parametr FEC však nebyl zahrnut.

#### Skutečné trasy A/B

Na veřejných trasách byly střídavě spuštěny klienty s 10 MSS a 16 MSS se stejným nekomprimovatelným souborem o velikosti 15,13 MiB; každá skupina obsahovala 5 kol, server zůstal na stejné verzi a měřil se parametr `elapsed_ms` synchronizačního enginu:

| Trasa   | Medián 10 MSS | Medián 16 MSS | Geometrický průměr párů | Počet výher |
| :----- | ----------: | ----------: | -----------: | ---: |
| c1→sea |     3783 ms |     3550 ms |        1.08x |  4/5 |
| c2→n1  |     1142 ms |     1091 ms |       1.035x |  4/5 |

Měřená ztráta paketů na obou trasách činila 9–27% a 5–12%, což je výrazně více než simulovaných 1%, ale 16 MSS bylo ve 4 z 5 kol rychlejší, což ukazuje, že výhoda není výhradně pro čisté trasy. V každé skupině došlo k jednomu návratu k původnímu chování, což odpovídalo kolísání veřejné sítě a nevykazovalo žádný souvislý trend.

#### Směr stahování n1→c1 A/B (2026-11)

Aby se zabránilo zkreslení způsobenému testováním pouze směru `push`, byly pomocí `msync pull` a démona `rsync` provedeny srovnávací testy stahování mezi stejnou dvojicí veřejných hostitelů. Server n1 obsahoval 132 MiB dat (128 MiB nekomprimovatelného souboru `rand.bin` + 1000 malých souborů po 4 KiB), klient c1 po každém kole vymazal cílový adresář a znovu stáhl data; msync využíval 4 UDP porty, rsync jediný TCP. Každá skupina byla spuštěna 3krát střídavě a měřil se medián; měření zahrnovalo spuštění procesu i zápis na disk.

| Scénář                   | Medián msync | Medián rsync |  Zrychlení |           Přenesená data msync |
| :--------------------- | ---------: | ---------: | ----: | -----------------------: |
| Úplných 132 MiB           |    4846 ms |   14611 ms | 3,02× |                 138,5 MB |
| Pouze 1000 malých souborů       |     953 ms |    9381 ms | 9,84× |                   4,2 MB |
| Existující kopie, vzdálená změna 1 MiB |    1078 ms |    9860 ms | 9,15× | 1,86 MB (opětovné využití 132,4 MB) |

Tři pozorování:

1. Při úplném stažení velkého souboru se zrychlení stabilně pohybuje kolem 3×; tři kola činila 5129 / 4690 / 4846 ms, zatímco rsync dosáhl 13325 / 14611 / 15105 ms, takže žádná jednotlivá odlehlá hodnota neovlivnila závěr.
2. Výhoda u malých souborů pramení z navázání spojení a dávkového indexování: démon rsync musí v každém kole znovu projít adresář a pro každý soubor provést vyjednávání, zatímco msync jednou relací stáhne celý strom adresáře; 953 ms již odpovídají dolní hranici pro procházení místního adresáře a 1000 operací `rename`.
3. Při inkrementálním přenosu 1 MiB se na lince přenese pouze 1,86 MB, `reused_bytes=132414144`, což potvrzuje fungování opětovného využití CDC; rsync sice rovněž přenáší pouze rozdílové bloky, ale stále musí provádět posuvný kontrolní součet 128 MiB, takže 9,5 s jsou převážně věnovány místnímu CPU. První kolo s dobou 1574 ms bylo delší než následující dvě kola (1078 / 1048 ms), což představovalo náklady na první vytvoření blokového indexu; stabilní stav je třeba posuzovat podle posledních dvou kol.

#### Reprodukce

```bash
# Orientovaná matice pro více hostitelů (jedno nasazení, selhané trasy se přeskočí a část výsledků se zachová)
bun msync/bench/run_matrix.js

# Simulace netns na jednom stroji: 100 ms RTT, 1% ztráta paketů, 4 porty
BIN=/path/to/linux/msync bash msync/bench/netns_sim.sh 100 1
```

> Nedokončené položky: `s5_inc_mid` z c1→n1 a `s2`–`s5` ze sea→n1 nebyly dokončeny kvůli vypršení časového limitu SSH na protější straně; rsync z n1→sea představuje dolní mez timeoutu 30 s. Výše uvedené mezery neovlivňují závěr, že „msync ve všech měřitelných scénářích není pomalejší než rsync“.
