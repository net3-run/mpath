### Avaliku interneti suunatud lingid

Teostame otseühendatavate avaliku interneti hostide vahel suunatud linkide paarikaupa teste: iga link paigaldatakse üks kord eraldi, seejärel käivitatakse järjest kuni 5 stsenaariumi, et vältida vahemälu moonutust, mis tekib siis, kui „sama masin on korraga nii klient kui ka server“. Kokku on 11 linki ja 48 kehtivat stsenaariumi; ülejäänud kombinatsioone ei kaasatud tulemüüri, NAT-i või SSH ajapiirangu tõttu.

Testi konfiguratsioon: 4-pordiline UDP-agregatsioon, `highspeed`-i ülekoormuskontroll, `--no-gitignore`; vastaspool on `msync serve --once`, klient on `msync push`. `rsync` kasutab `-a` ning mõlemad kasutavad sama juba paigaldatud korpuse puud. Ühe käivituse ajapiirang on 30 s; ajapiirangu korral märgitakse „ajapiirangust tingitud võit“ ega võltsita väärtusi.

#### Linkide ülevaade

| Link      | Stsenaariumide arv | msync kokku | rsync kokku | Kokku kiirendus | Stsenaariumipõhine geomeetriline keskmine |
| :-------- | -----: | ---------: | ---------: | -------: | -------------: |
| c1→sea    |      5 |     30.09s |     95.78s |    3.18x |          3.14x |
| c2→n1     |      5 |     21.87s |     79.64s |    3.64x |          3.70x |
| c3→sea    |      5 |     30.18s |     82.54s |    2.74x |          2.69x |
| local→sea |      5 |      2.94s |      6.72s |    2.28x |          2.13x |
| s1→n1     |      5 |     19.27s |     40.81s |    2.12x |          2.10x |
| c2→sea    |      5 |     33.39s |     95.28s |    2.85x |          2.84x |
| s1→sea    |      5 |     40.37s |     89.59s |    2.22x |          2.18x |
| c1→n1     |      4 |     16.89s |     33.97s |    2.01x |          2.00x |
| n1→sea    |      3 |     41.64s |       ajapiirang | ajapiirangust tingitud võit |              - |
| c3→n1     |      5 |     20.86s |     80.35s |    3.85x |          3.88x |
| sea→n1    |      1 |      6.87s |      7.94s |    1.16x |          1.16x |

#### Kiirendus stsenaariumiti

`s1_xz`: umbes 16 MiB mittekokkusurutav `.tar.xz`; `s2_tar`: umbes 18 MiB kokkusurutav `.tar`; `s3_small`: umbes 2000 väikest faili; `s4_inc_tail` / `s5_inc_mid`: olemasolevale koopiale 64 KiB sabalisanduse / keskosa lisanduse lisamine.

| Link      | s1_xz | s2_tar | s3_small | s4_inc_tail | s5_inc_mid |
| :-------- | ----: | -----: | -------: | ----------: | ---------: |
| c1→sea    | 3.53x |  3.50x |    3.53x |       2.53x |      2.76x |
| c2→n1     | 4.37x |  2.76x |    2.97x |       4.22x |      4.60x |
| c3→sea    | 2.39x |  3.89x |    2.60x |       2.14x |      2.73x |
| local→sea | 1.33x |  6.81x |    3.02x |       1.45x |      1.10x |
| s1→n1     | 2.25x |  2.86x |    1.45x |       2.24x |      1.97x |
| c2→sea    | 3.68x |  2.51x |    2.40x |       3.09x |      2.67x |
| s1→sea    | 3.08x |  2.13x |    1.96x |       2.34x |      1.63x |
| c1→n1     | 1.82x |  2.03x |    2.21x |       1.98x |          — |
| n1→sea    |  ajapiirang |   ajapiirang |     ajapiirang |           — |          — |
| c3→n1     | 4.17x |  4.12x |    3.06x |       3.56x |      4.69x |
| sea→n1    | 1.16x |      — |        — |           — |          — |

#### Mida andmed näitavad

1. Suure RTT ja paketikadudega lingid on peamine väljakutse. Mandritevahelised lingid nagu c1→sea, c2→n1 ja c3→n1 püsivad stabiilselt 2.5–4.7-kordsel kiirendusel; suunas n1→sea jõudis rsync kõigis kolmes stsenaariumis 30-sekundilise ajapiiranguni, samal ajal kui msync lõpetas 13–15 sekundiga. See näitab, et üksik TCP on suure BDP ja juhusliku paketikadu koosmõjul juba kasutuskõlbmatu, kuid mitme pordiga UDP-agregatsioon koos BBR-laadse ribalaiuse tuvastamisega suudab edasi liikuda.
2. Väikese RTT-ga linkidel on kasu väiksem. local→sea suuna sabalisanduse ja keskosa lisanduse kiirendus on vaid 1.10–1.45-kordne ning sea→n1 suuna kokkusurutamata üksiku faili kiirendus 1.16-kordne. Madala RTT korral ei ole rsync-i torustik veel RTT tõttu ummistunud ning msync-i käivitamine, ühenduse loomine ja iga ploki kinnitamine kujunevad fikseeritud kuluks; see ei ole läbilaskevõime kitsaskoht, vaid väikeste ülesannete kulude jaotamise probleem.
3. Väikeste failide stsenaarium sõltub kataloogiindeksist, mitte liinikiirusest. s3_small saavutas 9 testitaval lingil 1.45–3.53-kordse kiirenduse, mis on väiksem kui enamikul samade linkide suurte failide testidel; 2000 faili jagamine plokkideks, kokkuvõtete arvutamine ja failikaupa kettale kirjutamine võtsid märkimisväärse osa ajast. Edasise optimeerimise puhul tuleks eelistada indeksi/kettale kirjutamise torustikku, mitte lisada veel porte.
4. Lisanduste stsenaariume piirab endiselt nõue „kõigepealt võrrelda kokkuvõtteid“. Kui lisatakse vaid 64 KiB, peab msync endiselt skaneerima kogu indeksit; 3–7-sekundiliste suurte failide edastuse suhtes annab see endiselt 1.6–3.1-kordse kiirenduse, kuid absoluutsest ajast vastutab enamik indeksi läbivaatamine.

#### Kitsaskohad ja simulatsioonid

Ühe masina kahe võrgunimeruumi vahel injekteerisime `tc netem` abil 100 ms RTT ja juhusliku paketikadu (kummaski suunas 1%), et avaliku interneti müra isoleerimise järel kitsaskohti taasesitada:

| Katse                                        | Tulemus                                                  | Järeldus                              |
| :------------------------------------------- | :------------------------------------------------------- | :------------------------------------ |
| 0% paketikadu, 10 / 16 MSS                   | 1.55 s / 1.46 s                                          | 16 MSS on 6% kiirem, endiselt 1.58 korda kiirem kui rsync |
| 0% paketikadu, 20 / 32 MSS                   | 1.41 s / 1.34 s                                          | Puhas link on kiirem, kuid vt kahte järgmist rida |
| 32 MSS + marsruudi must auk                  | PMTUD tagasilangus 0.26 s → umbes 3 s                    | Väikeste pakettide kinnituspingi lisamise järel taastus 0.26 s |
| 24 MSS ja rohkem + 128 KiB mitme tee         | hio nelja tee test ebaõnnestus                           | Väike edastus surutakse ühele teele; 24 MSS ja rohkem ei kasutata |
| 1% paketikadu, 10 / 16 / 20 MSS              | 1.64 / 1.53 / 1.50 s                                     | 16 MSS on 7% kiirem                   |
| 5% paketikadu, 10 / 16 / 20 MSS              | 1.82 / 1.68 / 1.97 s                                     | 20 MSS puhul esineb äkilist paketikadu, 16 MSS on kõige stabiilsem |
| 0% paketikadu, sama lingi rsync              | 2.31 s                                                   | 16 MSS on 1.58 korda kiirem           |
| 1% pakkaotus, sama kanal rsync               | 2,78 s                                                   | 16 MSS 1,82 korda kiiremini           |
| 1% pakkaotus, `highspeed` / `balanced` / `smooth` | 80 / 4,9 / 3,65 Mbps                                    | pakkaotusel töötab ainult `highspeed`|
| 5% pakkaotus, 1 / 2 / 4 port                 | 30 / 59 / 70 Mbps (4,26 / 2,14 / 1,82 s)                 | 4 porti on parim; 1 port on rsyncist aeglasem 3,64 s |
| 1% pakkaotus, 4 / 8 port                     | 1,55 s / 1,62 s                                          | 8 porti ei anna lisaks, jääb 4 porti  |
| 1% pakkaotus, FEC 0 / 1 / 2 parituspaketti   | 1,64 s / 3,50 s / 2,50 s; võrgubaidid 16,7 / 30,5 / 49,7 MB | FEC ei anna stabiilset kasu, pigem aeglustab aken ja redundants |

Selle põhjal tehti kaks toetavat muudatust:

- `PmtudState` saadab MTU-st väiksema Pingi, kui järjest 3 suurt paketti kaotatakse ja hiljutist väikeste pakettide ACK-d ei ole; Pongi saamisel märgistatakse see tee "väikepakettidele saadavaks", nii et musta augu kiire taastumine ei sõltu enam rakenduskihist väikestest pakettidest. Paranduse ette 32 MSS viis `mixed_traffic_blackhole` taastumise 0,26 s-lt umbes 3 s-ni, pärast parandust naas 0,26 s-le ja `general_loss` ei teegi enam valeäratunde.
- `msync` sünkroonseanss kasutab 16 MSS-i, `mpath-core` raamatukogu vaikimisi hoiab IW10, et mitte mõjutada mittesünkroonneid kutsujaid. 20 MSS on 0% pakkaotusel kiirem (1,41 s), kuid 5% pakkaotusel halveneb 1,97 s-ni; 24 MSS ja rohkem sunnib 128 KiB ülekande pahtuma ühele tee. 16 MSS on 0/1/5% pakkaotusel vastavalt 6%/7%/8% kiirem ja neli teed kasutatakse ikka ühtlaselt.

FEC samuti halveneb: 1% pakkaotusel 1/2 parituspaketti kasvatab võrgubaidid 1,8/3,0 korraks ja lõpetusaeg muutub 1,64 s-st 3,50/2,50 s-ks; praeguses koodis puudub stabiilne kasutuspiirkond, seega `--fec-parity` parameetrit ei lisata, et vältida ekslikku kasutamist.

Lõplik järeldus: `highspeed` + 4 porti + 16 MSS on praegu stabiilseim kombinatsioon; suurem esialgne aken on eeliseks ainult puhtal kanaliel, kokkupuutel pakkaotusega või mitme tee väikeülekandega halveneb. Selles ringis tehti baaselamuse taaskorratavus (ühe korraga kogu maatriksi jooksmine, kanal kaupa ebaõnnestuse isoleerimine, osatulemuste püsimärgistamine, rsync demoni uuestiproovimine) ja PMTUD väikepaketi kinnitamine; FEC parameetrit ei lisata.

#### Reaalne kanal A/B

Publikul kanaliel vaheldumisi jookstakse sama 15,13 MiB komprimeerimatut faili 10 MSS ja 16 MSS klientidega, 5 vooru rühma kohta, server hoiab sama versiooni, võetakse sünkroonmootori `elapsed_ms`:

| Kanal  | 10 MSS mediaan | 16 MSS mediaan | Paari geomeetriline keskmine | Võidud |
| :----- | ----------: | ----------: | -----------: | ---: |
| c1→sea |     3783 ms |     3550 ms |        1.08x |  4/5 |
| c2→n1  |     1142 ms |     1091 ms |       1.035x |  4/5 |

Kahe kanali mõõdetud pakkaotus on vastavalt 9–27% ja 5–12%, mis on palju kõrgem kui simuleeritud 1%, kuid 16 MSS on endiselt 4/5 voorus kiirem, mis näitab, et kasu ei ole puhta kanali eripäraks. Igal rühmal on üks vooru tagasilükkamine, mis kuulub publiku võrgu võnkesse, pidevat trendi ei ole.

#### n1→c1 tõmmesuuna A/B (2026-11)

Et vältida ainult `push` mõõtmisest põhjustatud suuna kallutust, tehti ka `msync pull` ja `rsync` daemon samal avaliku võrgu paari tõmmetuse võrdlus. Server n1 hoiab 132 MiB korpust (128 MiB komprimeerimatu `rand.bin` + 1000 4 KiB väikefaili), klient c1 tühjendab igas voorus sihtkausa ja tõmbab uuesti; msync käib 4 UDP porti kaudu, rsync ühe TCP ühenduse kaudu. Iga rühm vaheldumisi 3 vooru, võetakse mediaan, ajaarvutamine hõlmab protsessi käivitamist ja kirjutamist kettale.

| stsenaarium             | msync mediaan | rsync mediaan |  kiirendus |         msync võrgubaidid |
| :--------------------- | ---------: | ---------: | ----: | -----------------------: |
| Kogu 132 MiB           |    4846 ms |   14611 ms | 3,02x |                138,5 MB |
| Ainult 1000 väikefaili |     953 ms |    9381 ms | 9,84x |                   4,2 MB |
| Olemas koop, kaugus muudeti 1 MiB |    1078 ms |    9860 ms | 9,15x | 1,86 MB (korduskasutus 132,4 MB) |

Kolm vaatlust:

1. Suurfaili koguandmuse tõmbamine on stabiilne umbes 3 korralt, kolm vooru vastavalt 5129 / 4690 / 4846 ms, rsync 13325 / 14611 / 15105 ms, üksik voori anomaaliat, mis dikteeriks järeldust, ei ole.
2. Väikefailide eelis tuleb ühenduse loomisest ja massiindekseerimisest: rsync daemon peab igas voorus uuesti loendama ja faili kaupa läbirandama, msync tõmbab ühes seansis terve kaustamõrgu, 953 ms on juba kohaliku kausta läbimise ja 1000 `rename` alumise piiri lähedal.
3. 1 MiB inkrement edastab vaid 1,86 MB võrgubaidi, `reused_bytes=132414144`, mis näitab, et CDC korduskasutus toimib; rsync, kuigi edastab samuti vaid eripakke, peab siiski 128 MiB kohta tegema rullivat kontrollsummat, 9,5 s kulub peamiselt kohalikule protsessorile. Esimene voor 1574 ms on kahe järgneva 1078 / 1048 ms eest kõrgem, mis on esimese kord blokiindeksi taastamise maksumus; stabiilses seisus tuleb vaadata kahte viimast vooru.

#### Kordust

```bash
# Mitmekohalised suundmatriks (ühe korraga, ebaõnnestunud kanal vahelejätmine ja osatulemuste säilitamine)
bun msync/bench/run_matrix.js

# Üksikmasina netns-simulatsioon: 100 ms RTT, 1% pakettide kadu, 4 porti
BIN=/path/to/linux/msync bash msync/bench/netns_sim.sh 100 1
```

> Teostamata kohad: c1→n1 suuna `s5_inc_mid` ning sea→n1 suuna `s2`–`s5` ei lõppenud vastaspoole SSH-i ajapiirangu tõttu; n1→sea suuna rsync on 30 s ajapiirangu alumine piir. Need puudujäägid ei mõjuta järeldust, et „msync ei ole mõõdetavates stsenaariumides kunagi rsync-ist aeglasem“.
