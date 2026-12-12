### Stefnd almenningshlekkir

Milli almenningshýsla sem hægt er að tengjast beint eru keyrðar stefndar pörunarmælingar á tenglum: hvert tengi er sett upp sjálfstætt einu sinni og síðan eru allt að 5 sviðsmyndir keyrðar í röð til að forðast skyndiminnisvillu þar sem „sama vélin er bæði biðlari og þjónn“. Alls eru 11 tengi og 48 gildar sviðsmyndir; aðrar samsetningar voru ekki teknar með vegna eldveggs, NAT eða SSH-tímamarka.

Mæliskilyrði: 4-hafa UDP-samlag, `highspeed` stíflustýring, `--no-gitignore`; mótaðili er `msync serve --once`, biðlarinn er `msync push`. `rsync` notar `-a` og sama uppsetta textatré og `msync`. Tímamörk fyrir eina keyrslu eru 30 s; tímamörk eru skráð sem „sigur á tímamörkum“ og engum gildum er brugðið.

#### Yfirlit yfir tengi

| Tengi      | Fjöldi sviðsmynda | msync samtals | rsync samtals | Heildarhröðun | Rúmfræðilegt meðaltal eftir sviðsmynd |
| :-------- | -----: | ---------: | ---------: | -------: | -------------: |
| c1→sea    |      5 |     30.09s |     95.78s |    3.18x |          3.14x |
| c2→n1     |      5 |     21.87s |     79.64s |    3.64x |          3.70x |
| c3→sea    |      5 |     30.18s |     82.54s |    2.74x |          2.69x |
| local→sea |      5 |      2.94s |      6.72s |    2.28x |          2.13x |
| s1→n1     |      5 |     19.27s |     40.81s |    2.12x |          2.10x |
| c2→sea    |      5 |     33.39s |     95.28s |    2.85x |          2.84x |
| s1→sea    |      5 |     40.37s |     89.59s |    2.22x |          2.18x |
| c1→n1     |      4 |     16.89s |     33.97s |    2.01x |          2.00x |
| n1→sea    |      3 |     41.64s |       Tímamörk | Sigur á tímamörkum |              - |
| c3→n1     |      5 |     20.86s |     80.35s |    3.85x |          3.88x |
| sea→n1    |      1 |      6.87s |      7.94s |    1.16x |          1.16x |

#### Hröðunarhlutfall eftir sviðsmynd

`s1_xz`: um 16 MiB óþjappanlegt `.tar.xz`; `s2_tar`: um 18 MiB þjappanlegt `.tar`; `s3_small`: um 2000 smáskrár; `s4_inc_tail` / `s5_inc_mid`: bæta 64 KiB við enda / miðju við fyrirliggjandi afrit.

| Tengi      | s1_xz | s2_tar | s3_small | s4_inc_tail | s5_inc_mid |
| :-------- | ----: | -----: | -------: | ----------: | ---------: |
| c1→sea    | 3.53x |  3.50x |    3.53x |       2.53x |      2.76x |
| c2→n1     | 4.37x |  2.76x |    2.97x |       4.22x |      4.60x |
| c3→sea    | 2.39x |  3.89x |    2.60x |       2.14x |      2.73x |
| local→sea | 1.33x |  6.81x |    3.02x |       1.45x |      1.10x |
| s1→n1     | 2.25x |  2.86x |    1.45x |       2.24x |      1.97x |
| c2→sea    | 3.68x |  2.51x |    2.40x |       3.09x |      2.67x |
| s1→sea    | 3.08x |  2.13x |    1.96x |       2.34x |      1.63x |
| c1→n1     | 1.82x |  2.03x |    2.21x |       1.98x |          — |
| n1→sea    |  Tímamörk |   Tímamörk |     Tímamörk |           — |          — |
| c3→n1     | 4.17x |  4.12x |    3.06x |       3.56x |      4.69x |
| sea→n1    | 1.16x |      — |        — |           — |          — |

#### Hvað segja gögnin

1. Tengi með háan RTT og pakkatap eru aðalvígvöllurinn. Milli heimsálfa, eins og c1→sea, c2→n1 og c3→n1, er hraðinn stöðugur 2,5–4,7 sinnum; í áttinni n1→sea féllu allar þrjár rsync-sviðsmyndir á 30 s tímamörkum en msync kláraði enn á 13–15 s. Það sýnir að ein TCP-tenging hefur gefist upp þegar hátt BDP og slembipakkatapp leggiast saman, en 4-hafa UDP-samlag + bandbreiddarskynjun í BBR-stíl getur enn haldið áfram.
2. Ávinningurinn minnkar á tenglum með lágan RTT. Viðbót við enda/miðju á local→sea er aðeins 1,10–1,45 sinnum og óþjappanleg ein skrá á sea→n1 er 1,16 sinnum. Þegar RTT er lágt er pípulögn rsync ekki enn stífluð af RTT; handaband, tengimyndun og blokkastaðfesting msync verða fastur kostnaður. Þetta er ekki þrepunartakmörkun heldur vandamál við að dreifa kostnaði lítilla verkefna.
3. Sviðsmyndir smáskráa ráðast af skráaskrá heldur en línuhraða. s3_small var 1,45–3,53 sinnum á 9 mælanlegum tenglum, lægra en flestar stórar skrár á sömu tenglum; flokkun, samantekt og skrif 2000 skráa í einu tóku verulegan hluta. Áframhaldandi hagræðing ætti fyrst að horfa til skráaskrár/skrifferlis en ekki að bæta við fleiri höfum.
4. Aukningarsviðsmyndir eru enn bundnar af „fyrst ber saman samantekt“. Þegar aðeins er bætt við 64 KiB þarf msync enn að skanna alla skráaskrána; eftir að því er dreift yfir 3–7 sekúndna stórskráarflutning er enn 1,6–3,1 sinnum, en algjöri tíminn er þegar ráðinn af skráaskráryfirferð.

#### Þrengsli og hermun

Milli tveggja netnafnrýma á einni vél er `tc netem` notað til að sprauta 100 ms RTT og slembipakkatappi (1% í hvora átt); eftir að almenningsnetshávaði er einangraður endurspeglast þrengslin:

| Tilraun                                         | Niðurstaða                                                     | Ályktun                                  |
| :------------------------------------------- | :------------------------------------------------------- | :------------------------------------ |
| 0% pakkatap, 10 / 16 MSS                         | 1.55 s / 1.46 s                                          | 16 MSS er 6% hraðara, enn 1.58 sinnum hraðara en rsync    |
| 0% pakkatap, 20 / 32 MSS                         | 1.41 s / 1.34 s                                          | Hreint tengi er hraðara, en sjá tvær línur hér fyrir neðan            |
| 32 MSS + svarthol í leið                            | PMTUD bakslag 0.26 s → um 3 s                               | Eftir að bæta við ping-staðfestingu smápakka batnaði í 0.26 s     |
| 24 MSS eða meira + 128 KiB fjölleið                 | hio fjögurra leiða prófun mistókst                                       | Lítil sending þrengdist á eina leið; 24 MSS eða meira er ekki notað |
| 1% pakkatap, 10 / 16 / 20 MSS                    | 1.64 / 1.53 / 1.50 s                                     | 16 MSS er 7% hraðara                          |
| 5% pakkatap, 10 / 16 / 20 MSS                    | 1.82 / 1.68 / 1.97 s                                     | 20 MSS sýnir sprengipakkatapp; 16 MSS er stöðugast      |
| 0% pakkatap, rsync á sama tengi                        | 2.31 s                                                   | 16 MSS er 1.58 sinnum hraðara                     |
| 1% pakatap, rsync á sama tengli                  | 2.78 s                                                   | 16 MSS er 1.82 sinnum hraðari         |
| 1% pakatap, `highspeed` / `balanced` / `smooth` | 80 / 4.9 / 3.65 Mbps                                     | Einungis `highspeed` notanlegt við pakatap |
| 5% pakatap, 1 / 2 / 4 gáttir                  | 30 / 59 / 70 Mbps (4.26 / 2.14 / 1.82 s)                | 4 gáttir best; 1 gátt þegar hægri en rsync 3.64 s |
| 1% pakatap, 4 / 8 gáttir                      | 1.55 s / 1.62 s                                          | Engin ávinningur við 8 gátta, halda áfram með 4 gáttir |
| 1% pakatap, FEC 0 / 1 / 2 jafnaðarpakkar     | 1.64 s / 3.50 s / 2.50 s; gögn á leið 16.7 / 30.5 / 49.7 MB | Engin stöðugur ávinningur af FEC; heldur hægð af vinstri og yfirfærslu |

Á þessu grundvelli voru tvær samhæft breytingar innleiddar:

- `PmtudState` sendir virkju ping sem er minna en MTU þegar 3 stórir pakkar tapaðir eru í röð og enginn nýlegur ACK lítilla pakka er á; þegar Pong er móttekið er sá leiti merktur sem „lítir pakkar nýttanlegir", þannig að hratt aftur við svarhnúpi þurfi ekki lengur að reiða sig á lítla pakka í forritunarskerðinu. Fyrir endurgerð dreg 32 MSS `mixed_traffic_blackhole` aftur frá 0.26 s í u.þ.b. 3 s, en eftir endurgerð kemur aftur í 0.26 s og `general_loss` kemst ekki í rangmælingu.
- Samræmðarskipti `msync` notar 16 MSS, en `mpath-core` safn heldur sjálfsögð IW10 til að forðast áhrif á samhæfðaraðila sem ekki eru samræmðir. 20 MSS er hraðari við 0% pakatap (1.41 s), en við 5% pakatap hægist í 1.97 s; 24 MSS eða meira kemur 128 KiB flutningi að þjást á einum leið. 16 MSS er 6%/7%/8% hraðari við 0/1/5% pakatap, og fjórir leitar eru í jafnrétti notuðir.

FEC tekur líka aftur: við 1% pakatap skipta 1/2 jafnaðarpakkar gögn á leið upp í 1.8/3.0 sinnum, en tími til framkvæmdar breytist hins vegar úr 1.64 s í 3.50/2.50 s; engin stöðug notkunarsvið er til í núverandi kóða, því `--fec-parity` atferli er ekki innleitt til að forðast rangnotkun.

Lokaniður: `highspeed` + 4 gáttir + 16 MSS er öruggasta samsetningin í þessu skapi; stærri upphaflegur vinstri er aðeins ytri á hreinu tengli og hægir við pakatap eða lítila flutninga á mörgum leiðum. Þessu var beitt um endurtektanleika gervistandala (einsetta einu sinni og keyra heila fylki, einangra mistök tengilinn fyrir tengil, varðbera hlutarafleiðingar, rsync vöktunartil endurtekning) og PMTUD lítila pakka staðfesting; FEC atferli var ekki innleitt.

#### Raunverulegir tenglar A/B

Á almennu neti var sama 15.13 MiB óþjappulegt skjal keyrt skipt um 10 MSS og 16 MSS skjöl, 5 umferðir í hverjum hópi, þjónustuskjöl í sömu útgáfu, með því að nota `elapsed_ms` samræmðarskipulags:

| Tengill | 10 MSS miðgildi | 16 MSS miðgildi | Para rúmfræðilegt meðaltal | Sigrar |
| :----- | ----------: | ----------: | -----------: | ---: |
| c1→sea |     3783 ms |     3550 ms |        1.08x |  4/5 |
| c2→n1  |     1142 ms |     1091 ms |       1.035x |  4/5 |

Mælt pakkatap á tveimur leiðum var 9–27% og 5–12%, mun hærra en 1% í hermun, en 16 MSS var samt hraðara í 4 af 5 lotum, sem sýnir að ávinningurinn er ekki einungis fyrir hreinar leiðir. Í hverjum hópi var ein lota með afturfalli, sem er sveifla á almennu neti, án samfelldrar tilhneigingar.

#### n1→c1 í pull-stefnu A/B (2026-11)

Til að forðast stefnuskekkju vegna þess að aðeins er mælt með `push`, var einnig gerður samanburður á pull með `msync pull` og `rsync` daemon á sama pari af opinberum netþjónum. Þjónninn n1 geymir 132 MiB gagnasafn (128 MiB óþjappað `rand.bin` + 1000 4 KiB smáskrár), og biðlarinn c1 hreinsar markmöppuna og sækir aftur í hverri lotu; msync notar 4 UDP-gáttir, rsync notar eina TCP-tengingu. Hver hópur keyrði 3 lotur til skiptis, miðgildi tekið, og tímamælingin nær yfir ræsingu ferlis og skrift á disk.

| Atburðarás | msync miðgildi | rsync miðgildi | hraðaaukning | msync netbæti |
| :--------------------- | ---------: | ---------: | ----: | -----------------------: |
| Fullt 132 MiB | 4846 ms | 14611 ms | 3.02x | 138.5 MB |
| Aðeins 1000 smáskrár | 953 ms | 9381 ms | 9.84x | 4.2 MB |
| Afrit þegar til, 1 MiB breytt á fjarlægum enda | 1078 ms | 9860 ms | 9.15x | 1.86 MB (endurnýtt 132.4 MB) |

Þrjár athuganir:

1. Full pull á stórum skrám er stöðugt um 3x, þrjár lotur voru 5129 / 4690 / 4846 ms, rsync 13325 / 14611 / 15105 ms; ekkert einstakt útlægt gildi í einni lotu réð niðurstöðunni.
2. Kosturinn fyrir smáskrár kemur frá tengjauppsetningu og lotuvísun: rsync daemon þarf að telja upp og semja um hverja skrá í hverri lotu, msync sækir allt skráatréð í einni setu, og 953 ms er nálægt neðri mörkum staðbundinnar skráatrésyfirferðar og 1000 `rename`.
3. 1 MiB viðbót sendir aðeins 1.86 MB netbæti, `reused_bytes=132414144`, sem sýnir að CDC-endurnotkun virkar; rsync sendir einnig aðeins mismunandi blokkir, en þarf samt að gera rúllandi prófsummu á 128 MiB, og 9.5 s fara að mestu í staðbundna CPU. Fyrsta lota 1574 ms er hærri en seinni tvær 1078 / 1048 ms, sem er kostnaðurinn við að endurbyggja blokkarvísinn í fyrsta sinn; í stöðugu ástandi ætti að horfa á seinni tvær loturnar.

#### Endurgerð

```bash
# Fjölvélastýrt stefnufylki (sett upp einu sinni, misheppnuðum leiðum sleppt og hluta niðurstaðna haldið)
bun msync/bench/run_matrix.js

# Einhleyp netns-hermun: 100 ms RTT, 1% pakkahöfn, 4 höfn
BIN=/path/to/linux/msync bash msync/bench/netns_sim.sh 100 1
```

> Ólokin hlutir: `s5_inc_mid` frá c1→n1 og `s2`–`s5` frá sea→n1 kláruðust ekki vegna SSH-tímaúrtaks á mótpartinum; rsync frá n1→sea var takmarkað 30 s tímaúrtaki (neðri mörk). Þessi skortur hefur engin áhrif á niðurstöðuna að „msync er í öllum mælanlegum aðstæðum alltaf ekki hægara en rsync“.
