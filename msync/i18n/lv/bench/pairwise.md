### Publiskā tīkla virzītā saite

Starp publiskajā tīklā tieši sasniedzamiem hostiem veic virzītu saišu pārbaudi pa pāriem: katra saite tiek izvietota vienreiz, pēc tam secīgi tiek palaisti ne vairāk kā 5 scenāriji, lai izvairītos no kešatmiņas novirzēm, ko rada “tā pati mašīna darbojas gan kā klients, gan kā serveris”. Kopā ir 11 saites un 48 derīgi scenāriji; pārējās kombinācijas netika iekļautas ugunsmūra, NAT vai SSH laika pārsniegšanas dēļ.

Testa parametri: 4 portu UDP apvienošana, `highspeed` noslīdēšanas kontrole, `--no-gitignore`; pretējā galā darbojas `msync serve --once`, bet klients — `msync push`. `rsync` izmanto `-a` un to pašu jau izvietoto tekstu koku, ko `msync`. Maksimālais vienas darbības laika pārsniegšanas slieksnis ir 30 s; laika pārsniegšanu reģistrē kā “uzvaru laika pārsniegšanas dēļ”, neveidojot viltotus skaitliskos datus.

#### Saišu pārskats

| Saite      | Scenāriju skaits | msync kopā | rsync kopā | Kopējais paātrinājums | Ģeometriskais vidējais pa scenārijiem |
| :-------- | -----: | ---------: | ---------: | -------: | -------------: |
| c1→sea    |      5 |     30.09s |     95.78s |    3.18x |          3.14x |
| c2→n1     |      5 |     21.87s |     79.64s |    3.64x |          3.70x |
| c3→sea    |      5 |     30.18s |     82.54s |    2.74x |          2.69x |
| local→sea |      5 |      2.94s |      6.72s |    2.28x |          2.13x |
| s1→n1     |      5 |     19.27s |     40.81s |    2.12x |          2.10x |
| c2→sea    |      5 |     33.39s |     95.28s |    2.85x |          2.84x |
| s1→sea    |      5 |     40.37s |     89.59s |    2.22x |          2.18x |
| c1→n1     |      4 |     16.89s |     33.97s |    2.01x |          2.00x |
| n1→sea    |      3 |     41.64s |       Laika pārsniegums | Uzvara laika pārsniegšanas dēļ |              - |
| c3→n1     |      5 |     20.86s |     80.35s |    3.85x |          3.88x |
| sea→n1    |      1 |      6.87s |      7.94s |    1.16x |          1.16x |

#### Paātrinājuma attiecība pa scenārijiem

`s1_xz`: aptuveni 16 MiB nesaspiests `.tar.xz`; `s2_tar`: aptuveni 18 MiB saspiežams `.tar`; `s3_small`: aptuveni 2000 mazu failu; `s4_inc_tail` / `s5_inc_mid`: esošajai kopijai pievieno 64 KiB beigu / vidus inkrementālo daļu.

| Saite      | s1_xz | s2_tar | s3_small | s4_inc_tail | s5_inc_mid |
| :-------- | ----: | -----: | -------: | ----------: | ---------: |
| c1→sea    | 3.53x |  3.50x |    3.53x |       2.53x |      2.76x |
| c2→n1     | 4.37x |  2.76x |    2.97x |       4.22x |      4.60x |
| c3→sea    | 2.39x |  3.89x |    2.60x |       2.14x |      2.73x |
| local→sea | 1.33x |  6.81x |    3.02x |       1.45x |      1.10x |
| s1→n1     | 2.25x |  2.86x |    1.45x |       2.24x |      1.97x |
| c2→sea    | 3.68x |  2.51x |    2.40x |       3.09x |      2.67x |
| s1→sea    | 3.08x |  2.13x |    1.96x |       2.34x |      1.63x |
| c1→n1     | 1.82x |  2.03x |    2.21x |       1.98x |          — |
| n1→sea    |  Laika pārsniegums |   Laika pārsniegums |     Laika pārsniegums |           — |          — |
| c3→n1     | 4.17x |  4.12x |    3.06x |       3.56x |      4.69x |
| sea→n1    | 1.16x |      — |        — |           — |          — |

#### Ko liecina dati

1. Galvenā izaicinājumu zona ir saites ar lielu RTT un zaudējumiem. Starpkontinentālās saites, piemēram, c1→sea, c2→n1 un c3→n1, stabilu sniegumu nodrošina 2,5–4,7 reižu paātrinājums; virzienā n1→sea rsync visos trijos scenārijos pārsniedza 30 s, savukārt msync joprojām pabeidza darbību 13–15 s laikā. Tas liecina, ka viena TCP savienojuma gadījumā, apvienojoties lielam BDP un nejaušiem zaudējumiem, savienojums jau kļūst nederīgs, bet vairāku portu UDP apvienošana kopā ar BBR tipa joslas platuma noteikšanu joprojām ļauj turpināt pārraidi.
2. Saites ar mazu RTT sniegtais ieguvums samazinās. Saites local→sea beigu / vidus inkrementālajām daļām paātrinājums ir tikai 1,10–1,45 reizes, bet nesaspiestam vienam failam saites sea→n1 gadījumā — 1,16 reizes. Kad RTT ir mazs, rsync pipeline vēl nav ierobežots ar RTT, savukārt msync sākumpieraksts, savienojuma izveide un apstiprinājums par katru bloku kļūst par fiksētām izmaksām; šajā gadījumā problēma nav caurlaides spējas, bet gan mazu uzdevumu izmaksu sadalījums.
3. Mazo failu scenārijs ir atkarīgs no kataloga indeksa, nevis no līnijas ātruma. Scenārijā s3_small 9 testējamajās saitēs paātrinājums ir 1,45–3,53 reizes, kas ir mazāk nekā lielāko failu gadījumā tajās pašās saitēs; 2000 failu sadalīšana blokos, kopsavilkumu aprēķināšana un failu secīga pierakstīšana aizņem ievērojamu daļu laika. Turpmākos uzlabojumus vajadzētu vispirms koncentrēt uz indeksa / pierakstīšanas pipeline, nevis papildu portu pievienošanu.
4. Inkrementālie scenāriji joprojām ir ierobežoti ar “vispirms salīdzina kopsavilkumus” principu. Pievienojot tikai 64 KiB, msync joprojām ir jāpārbauda viss indekss; sadalot izmaksas pa 3–7 sekundes ilgu lielu failu pārraidi, paātrinājums joprojām ir 1,6–3,1 reizes, taču absolūto laiku jau galvenokārt nosaka indeksa apstrāde.

#### Šaurvietas un simulācija

Vienā mašīnā starp divām tīkla vārdu telpām ar `tc netem` injicē 100 ms RTT un nejaušus zaudējumus (1% katrā virzienā), lai izolētu publiskā tīkla troksni un reproducētu šaurvietu:

| Eksperiments                                         | Rezultāts                                                     | Secinājums                                  |
| :------------------------------------------- | :------------------------------------------------------- | :------------------------------------ |
| 0% zaudējumu, 10 / 16 MSS                         | 1.55 s / 1.46 s                                          | 16 MSS ir par 6% ātrāks, joprojām 1,58 reizes ātrāks par rsync    |
| 0% zaudējumu, 20 / 32 MSS                         | 1.41 s / 1.34 s                                          | Tīrā saitē ātrāk, bet skatīt divas turpmākās rindas            |
| 32 MSS + ceļa melnais caurums                            | PMTUD atkāpšanās 0,26 s → aptuveni 3 s                               | Pēc mazo pakotņu apstiprinājuma ping pievienošanas atjaunojās 0,26 s     |
| 24 MSS un vairāk + 128 KiB daudzceļu                 | hio četrceļu tests neizdevās                                       | Mazā pārraide tiek saspiesta vienā ceļā; 24 MSS un vairāk netiek izmantots |
| 1% zaudējumu, 10 / 16 / 20 MSS                    | 1.64 / 1.53 / 1.50 s                                     | 16 MSS ir par 7% ātrāks                          |
| 5% zaudējumu, 10 / 16 / 20 MSS                    | 1.82 / 1.68 / 1.97 s                                     | 20 MSS gadījumā rodas pēkšņi zaudējumi; 16 MSS ir stabilākais      |
| 0% zaudējumu, tajā pašā saitē rsync                        | 2.31 s                                                   | 16 MSS ir 1,58 reizes ātrāks                     |
| 1% paketu zudumi, rsync tajā pašā kanālā | 2,78 s | 16 MSS ātrāks 1,82 reizes |
| 1% paketu zudumi, `highspeed` / `balanced` / `smooth` | 80 / 4,9 / 3,65 Mbps | Ja paketu zudumi, lietots tikai `highspeed` |
| 5% paketu zudumi, 1 / 2 / 4 porti | 30 / 59 / 70 Mbps (4,26 / 2,14 / 1,82 s) | 4 porti ir optimālākie; 1 ports jau ir lēnāks par rsync 3,64 s |
| 1% paketu zudumi, 4 / 8 porti | 1,55 s / 1,62 s | 8 portiem nav uzlabojuma, saglabā 4 portus |
| 1% paketu zudumi, FEC 0 / 1 / 2 paritātes paketes | 1,64 s / 3,50 s / 2,50 s; tīklā pārsūtītie bāji 16,7 / 30,5 / 49,7 MB | FEC nav stabilas priekšrocības, loga un pārsūtīšanas dēļ tieši palēnina |

Attiecībā uz to tika ieviestas divas papildu izmaiņas:

- `PmtudState`, ja nepārtraukti 3 lielas paketes zudušas un nav nesen mazas paketes ACK, aktīvi nosūta mazāku par MTU Ping; saņemot Pong, šo ceļu marķē kā "sasniedzams ar mazām paketēm", lai melnā cauruma ātrā atkāpšanās vairs nav atkarīga no lietojumlīmeņa mazās paketes plūsmas. Pirms labojuma 32 MSS `mixed_traffic_blackhole` atkāpšanos palielina no 0,26 s līdz aptuveni 3 s, pēc labojuma atgriežas uz 0,26 s, `general_loss` vairs nesniedz kļūdainu atpazīšanu.
- `msync` sinkronizācijas sesija ņem 16 MSS, `mpath-core` bibliotēka noklusējumā saglabā IW10, lai izvairītos no ietekmes uz nesinkronizācijas izsaucējiem. 20 MSS ar 0% zudumiem ir ātrāks (1,41 s), bet ar 5% zudumiem degradējas uz 1,97 s; 24 MSS un vairāk liek 128 KiB pārsūtījumam izmantot vienu ceļu. 16 MSS ar 0/1/5% zudumiem ir attiecīgi 6%/7%/8% ātrāks, un četri ceļi joprojām tiek vienmērīgi izmantoti.

FEC arī atpakaļlikšana: ar 1% paketu zudumiem 1/2 paritātes paketes tīklā pārsūtītos bājus paplašina līdz 1,8/3,0 reizēm, pabeigšanas laiks pretējādi no 1,64 s kļūst par 3,50/2,50 s; pašreizējā kodā nav stabila lietošanas diapazona, tāpēc `--fec-parity` parametrs netiek iekļauts, lai izvairītos no nepareizas izmantošanas.

Galīgais secinājums: `highspeed` + 4 porti + 16 MSS ir pašlaik stabilākā kombinācija; lielāks sākotnējais logs ir labāks tikai tīros kanālos, saskaroties ar paketu zudumiem vai daudzceļa maziem pārsūtījumiem tas degradējas. Šajā apgājienā tika ieviestas bāzes reproducējamība (viens izvietojums, visa matrica, kanāla kļūdu izolācija, daļēju rezultātu saglabāšana, rsync daemons atkārtošana) un PMTUD mazās paketes apstiprinājums, FEC parametrs netiek iekļauts.

#### Reāla kanāla A/B

Publiskajā tīklā ar to pašu 15,13 MiB nesaspiežamo failu maiņā palaiž 10 MSS un 16 MSS klientus, katrā grupā 5 apgājiem, serveris saglabā to pašu versiju, ņemot sinkronizācijas dzinēja `elapsed_ms`:

| Kanāls | 10 MSS mediāns | 16 MSS mediāns | Pāra ģeometriskais vidējais | Uzvaras |
| :----- | ----------: | ----------: | -----------: | ---: |
| c1→sea |     3783 ms |     3550 ms |        1.08x |  4/5 |
| c2→n1  |     1142 ms |     1091 ms |       1.035x |  4/5 |

Abos kanālos faktiski izmērītie paketu zudumi attiecīgi ir 9–27% un 5–12%, kas ir ievērojami lielāki par simulācijas 1%, bet 16 MSS joprojām 4/5 apgājos ir ātrāks, kas liecina, ka priekšrocība nav tikai tīra kanāla. Katrā grupā ir viens atpakas apgājiens, kas pieder publiskā tīkla svārstībām, nav nepārtraukta trenda.

#### n1→c1 izpūtīšanas virziena A/B (2026-11)

Lai izvairītos no virziena nobīdes, testējot tikai `push`, ar `msync pull` un `rsync` daemon to pašu publiskā tīkla hostu pāri veica izpūtīšanas salīdzinājumu. Serveris n1 tur 132 MiB korpusu (128 MiB nesaspiežams `rand.bin` + 1000 4 KiB mazie faili), klients c1 katrā apgājienā izdzēš mērķa katalogu un atkal izņem; msync izmanto 4 UDP portus, rsync izmanto vienu TCP kanālu. Katra grupa maiņā palaiž 3 apgājiem, ņem mediānu, laika mērījums ietver procesu palaišanu un diska rakstīšanu.

| Scenārijs | msync mediāns | rsync mediāns | Paātrinājums | msync tīkla bāji |
| :--------------------- | ---------: | ---------: | ----: | -----------------------: |
| Pilns 132 MiB | 4846 ms | 14611 ms | 3,02x | 138,5 MB |
| Tikai 1000 mazie faili | 953 ms | 9381 ms | 9,84x | 4,2 MB |
| Ir kopija, attālpusē mainīts 1 MiB | 1078 ms | 9860 ms | 9,15x | 1,86 MB (atkārtoti 132,4 MB) |

Trīs novērojumi:

1. Lielo failu pilns izpūtīšs stabilizējas ap 3 reizēm, trīs apgājiem attiecīgi 5129 / 4690 / 4846 ms, rsync ir 13325 / 14611 / 15105 ms, nav viena apgabāla novirzes, kas noteiktu secinājumu.
2. Mazo failu priekšrocība nāk no savienojuma izveides un kopmasu indeksēšanas: rsync daemon katrā apgājienā atkal saraksto failu un failu pa failam vienošanos, msync ar vienu sesiju izņem visu kataloga koku, 953 ms ir tuvu lokālā kataloga izskatīšanas un 1000 `rename` operāciju apakšējai robežai.
3. 1 MiB inkrementāls pārsūta tikai 1,86 MB tīkla bājus, `reused_bytes=132414144`, kas liecina, ka CDC atlase darbojas; rsync, lai gan arī pārsūta tikai atšķirīgos blokus, tomēr joprojām veic 128 MiB ritošo validāciju, 9,5 s galvenokārt tiek tērēti lokālajam CPU. Pirmā apgabāla 1574 ms ir augstāka par diviem nākamo 1078 / 1048 ms, tas ir pirms reizes bloku indeksa atveidošanas izmaksas, stacionārajā režīmā jāskatās pēdējos divus apgājiem.

#### Atkārtošana

```bash
# Daudzgaidīt virzīta matrica (izvietots vienu reizi, kļūdošie kanāli izlaisti un daļējie rezultāti saglabāti)
bun msync/bench/run_matrix.js

# Vienas mašīnas netns simulācija: 100 ms RTT, 1% pakešu zudumu, 4 porti
BIN=/path/to/linux/msync bash msync/bench/netns_sim.sh 100 1
```

> Nepabeigtie elementi: c1→n1 `s5_inc_mid`, sea→n1 `s2`–`s5` netika izpildīti līdz galam, jo pretējās puses SSH savienojumam iestājās taimauts; n1→sea rsync 30 s ir taimauta apakšējā robeža. Šīs nepilnības neietekmē secinājumu, ka “msync visos izmērāmos scenārijos nav lēnāks par rsync”.
