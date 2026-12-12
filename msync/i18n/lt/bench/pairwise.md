### Viešojo interneto nukreiptosios jungtys

Tarp tiesiogiai susijungiančių viešojo interneto prieglobų atliekami nukreiptųjų jungčių poriniai matavimai: kiekviena jungtis diegiama atskirai, o paskui nuosekliai paleidžiama ne daugiau kaip 5 scenarijai, kad būtų išvengta talpyklos iškraipymų, kai „tas pats įrenginys veikia ir kaip klientas, ir kaip serveris". Iš viso – 11 jungčių ir 48 galiojantys scenarijai; kitos kombinacijos neįtrauktos dėl užkardų, NAT arba SSH laiko perėjimo.

Testavimo sąlygos: 4 uostų UDP agregavimas, `highspeed` spūsties kontrolė, `--no-gitignore`; priešingoje pusėje – `msync serve --once`, kliente – `msync push`. `rsync` naudoja `-a` ir tą pačią jau įdiegtą korpuso medieną kaip `msync`. Vieno bandymo laiko perėjimo riba – 30 s; perėjimas skaičiuojamas kaip „laiko perėjimas – pergalė", vertės nesuklastojamos.

#### Jungčių apžvalga

| Jungtis      | Scenarijų sk. | msync iš viso | rsync iš viso | Bendras spartinimas | Geometrinis vidurkis pagal scenarijus |
| :-------- | -----: | ---------: | ---------: | -------: | -------------: |
| c1→sea    |      5 |     30.09s |     95.78s |    3.18x |          3.14x |
| c2→n1     |      5 |     21.87s |     79.64s |    3.64x |          3.70x |
| c3→sea    |      5 |     30.18s |     82.54s |    2.74x |          2.69x |
| local→sea |      5 |      2.94s |      6.72s |    2.28x |          2.13x |
| s1→n1     |      5 |     19.27s |     40.81s |    2.12x |          2.10x |
| c2→sea    |      5 |     33.39s |     95.28s |    2.85x |          2.84x |
| s1→sea    |      5 |     40.37s |     89.59s |    2.22x |          2.18x |
| c1→n1     |      4 |     16.89s |     33.97s |    2.01x |          2.00x |
| n1→sea    |      3 |     41.64s |       Laikas baigtas | Laiko perėjimas – pergalė |              - |
| c3→n1     |      5 |     20.86s |     80.35s |    3.85x |          3.88x |
| sea→n1    |      1 |      6.87s |      7.94s |    1.16x |          1.16x |

#### Spartinimo koeficientai pagal scenarijus

`s1_xz`: maždaug 16 MiB nesuglaudžomo `.tar.xz`; `s2_tar`: maždaug 18 MiB suglaudžiamo `.tar`; `s3_small`: maždaug 2000 mažų failų; `s4_inc_tail` / `s5_inc_mid`: prie jau turimos kopijos pridedamas 64 KiB pabaigos / vidurio inkrementas.

| Jungtis      | s1_xz | s2_tar | s3_small | s4_inc_tail | s5_inc_mid |
| :-------- | ----: | -----: | -------: | ----------: | ---------: |
| c1→sea    | 3.53x |  3.50x |    3.53x |       2.53x |      2.76x |
| c2→n1     | 4.37x |  2.76x |    2.97x |       4.22x |      4.60x |
| c3→sea    | 2.39x |  3.89x |    2.60x |       2.14x |      2.73x |
| local→sea | 1.33x |  6.81x |    3.02x |       1.45x |      1.10x |
| s1→n1     | 2.25x |  2.86x |    1.45x |       2.24x |      1.97x |
| c2→sea    | 3.68x |  2.51x |    2.40x |       3.09x |      2.67x |
| s1→sea    | 3.08x |  2.13x |    1.96x |       2.34x |      1.63x |
| c1→n1     | 1.82x |  2.03x |    2.21x |       1.98x |          — |
| n1→sea    |  Laikas baigtas |   Laikas baigtas |     Laikas baigtas |           — |          — |
| c3→n1     | 4.17x |  4.12x |    3.06x |       3.56x |      4.69x |
| sea→n1    | 1.16x |      — |        — |           — |          — |

#### Ką parodo duomenys

1. Didelio RTT ir paketų praradimo jungtys – pagrindinė darbo sritis. Tarpžemyninės jungtys c1→sea, c2→n1, c3→n1 stabiliai siekia 2,5–4,7 karto spartėjimo; kryptimi n1→sea visais trimis rsync scenarijais pasiekiamas 30 s laiko perėjimas, o msync vis tiek užbaigia darbą per 13–15 s. Tai rodo, kad viena TCP jungtis, kai didelis BDP sutampa su atsitiktiniu paketų praradimu, jau neveikia, tačiau kelių uostų UDP agregavimas + BBR tipo pralaidumo nustatymas vis tiek leidžia tęsti perdavimą.
2. Mažo RTT jungčių nauda susiaurėja. Local→sea pabaigos / vidurio inkrementai suteikia tik 1,10–1,45 karto spartėjimą, o sea→n1 nesuglaudžiamas vienas failas – 1,16 karto. Kai RTT mažas, rsync konvejeris dar nėra apribotas RTT, todėl msync rankos paspaudimas, jungties kūrimas ir blokų po vieną patvirtinimas tampa pastoviomis sąnaudomis; tai ne pralaidumo, o mažų užduočių sąnaudų paskirstymo problema.
3. Mažų failų scenarijuose rezultatas priklauso nuo katalogo indekso, o ne nuo linijos spartos. s3_small per 9 išmatuojamas jungtis pasiekia 1,45–3,53 karto spartėjimą, t. y. mažiau nei dauguma tų pačių jungčių didelių failų rezultatų; 2000 failų suskaidymas, santraukų apskaičiavimas ir failų po vieną įrašymas užima didžiulę dalį laiko. Tolesniam optimizavimui pirmiausia verta tobulinti indekso ir įrašymo konvejerius, o ne pridėti dar daugiau uostų.
4. Inkrementiniai scenarijai vis dar ribojami reikalavimo „pirmiausia palyginti santraukas". Nors pridedama tik 64 KiB, msync vis tiek turi peržiūrėti visą indeksą; perskaičiavus didelių failų, trunkančių 3–7 s, perdavimo metu, spartinimas siekia 1,6–3,1 karto, tačiau absoliučią trukmę jau lemia indekso peržiūra.

#### Trūkumai ir modeliavimas

Viename įrenginyje, naudojant du tinklo erdvėvardžius, su `tc netem` sukeliamas 100 ms RTT ir atsitiktinis paketų praradimas (po 1 % kiekvienai krypčiai). Atskyrus viešojo interneto triukšmą, trūkumai atkartojami:

| Eksperimentas                                         | Rezultatas                                                     | Išvada                                  |
| :------------------------------------------- | :------------------------------------------------------- | :------------------------------------ |
| 0 % paketų praradimo, 10 / 16 MSS                         | 1.55 s / 1.46 s                                          | 16 MSS – 6 % greitesnis ir vis tiek 1,58 karto greitesnis už rsync    |
| 0 % paketų praradimo, 20 / 32 MSS                         | 1.41 s / 1.34 s                                          | Švari jungtis veikia greičiau, tačiau žr. dvi toliau pateiktas eilutes            |
| 32 MSS + kelio juodoji skylė                            | PMTUD grįžta į 0,26 s → maždaug 3 s                               | Įtraukus mažų paketų patvirtinimo ping, rezultatas grįžta į 0,26 s     |
| 24 MSS ir daugiau + 128 KiB kelių kelių perdavimas                 | hio keturių kelių testas nepavyko                                       | Mažas perdavimas susitelkia viename kelyje, todėl 24 MSS ir daugiau nenaudojama |
| 1 % paketų praradimo, 10 / 16 / 20 MSS                    | 1.64 / 1.53 / 1.50 s                                     | 16 MSS – 7 % greitesnis                          |
| 5 % paketų praradimo, 10 / 16 / 20 MSS                    | 1.82 / 1.68 / 1.97 s                                     | 20 MSS pasireiškia staigus paketų praradimas, 16 MSS – stabiliausias      |
| 0 % paketų praradimo, ta pati jungtis su rsync                        | 2.31 s                                                   | 16 MSS – 1,58 karto greitesnis                     |
| 1% paketų praradimas, tas pats kanalas, rsync                        | 2.78 s                                                   | 16 MSS – 1,82 karto greičiau                     |
| 1% paketų praradimas, `highspeed` / `balanced` / `smooth` | 80 / 4,9 / 3,65 Mbps                                     | Prarandant paketus veikia tik `highspeed`           |
| 5% paketų praradimas, 1 / 2 / 4 portai                      | 30 / 59 / 70 Mbps (4,26 / 2,14 / 1,82 s)                | 4 portai – geriausias variantas; 1 portas jau lėtesnis už rsync 3,64 s |
| 1% paketų praradimas, 4 / 8 portai                          | 1,55 s / 1,62 s                                          | 8 portai neprideda naudos, lieka 4 portai             |
| 1% paketų praradimas, FEC 0 / 1 / 2 lyginimo paketai                | 1,64 s / 3,50 s / 2,50 s; realiai perduota 16,7 / 30,5 / 49,7 MB | FEC nestabiliai duoda naudos, o langas ir perteklius dar labiau sulėtina    |

Remiantis tuo įgyvendinti du susijusius pakeitimus:

- `PmtudState`, kai nuosekliai prarandami 3 dideli paketai ir nėra naujesnių mažų paketų ACK, aktyviai nusiunčia mažesnį nei MTU Ping; gavęs Pong pažymi šį kelią kaip „pasiekiamą mažais paketais", kad juodoji skylė greitai atsitrauktų ir nebesikliautų mažais taikomosios sluoksnio srautais. Prieš pataisymą 32 MSS `mixed_traffic_blackhole` atsitraukimo laiką pailgino nuo 0,26 s iki maždaug 3 s, po pataisymo grįžo į 0,26 s, o `general_loss` nebesukelia klaidingų sprendimų.
- `msync` sinchronizacijos sesijai naudojama 16 MSS, o `mpath-core` bibliotekoje numatytoji IW10 išlieka, kad nebūtų paveikti nesusiję kvietėjai. 20 MSS esant 0% paketų praradimui veikia greičiau (1,41 s), bet esant 5% praradimui rezultatas prastėja iki 1,97 s; 24 MSS ir daugiau verčia 128 KiB perdavimą susigrūsti į vieną kelią. 16 MSS esant 0/1/5% paketų praradimui yra atitinkamai 6%/7%/8% greitesnis, o visi keturi kanalai vis tiek naudojami tolygiai.

FEC taip pat nesuteikia naudos: esant 1% paketų praradimui 1/2 lyginimo paketų realiai perduodamų baitų kiekį padidina iki 1,8/3,0 karto, o užbaigimo laikas, priešingai, pailgėja nuo 1,64 s iki 3,50/2,50 s; dabartiniame kode nėra stabilios taikymo srities, todėl `--fec-parity` parametras neįtraukiamas, kad nebūtų klaidingai naudojamas.

Galutinė išvada: `highspeed` + 4 portai + 16 MSS yra stabiliausias derinys; didesnis pradinis langas pranašesnis tik švariais kanalais, o prarandant paketus ar atliekant mažus perdavimus keliais keliais rezultatas prastėja. Šiame etape užtikrinta etaloninių bandymų atkuriamumas (vienkartinis diegimas paleidžiant visą matricą, atskirų kanalų gedimų izoliavimas, dalies rezultatų išsaugojimas, rsync demono kartojami bandymai) bei PMTUD mažų paketų patvirtinimas, tačiau FEC parametras neįtrauktas.

#### Tikrų kanalų A/B bandymai

Per viešuosius kanalus alternatyviai paleidus 10 MSS ir 16 MSS klientus su tuo pačiu 15,13 MiB nespaudžiamu failu, po 5 bandymus kiekvienai grupei, išlaikant tą pačią serverio versiją, imamas sinchronizavimo variklio `elapsed_ms`:

| Kanalas   | 10 MSS mediana | 16 MSS mediana | porinis geometrinis vidurkis | pergalių skaičius |
| :----- | ----------: | ----------: | -----------: | ---: |
| c1→sea |     3783 ms |     3550 ms |        1.08x |  4/5 |
| c2→n1  |     1142 ms |     1091 ms |       1.035x |  4/5 |

Abiejų kanalų išmatuotas paketų praradimas buvo atitinkamai 9–27% ir 5–12% – gerokai daugiau nei imituotame 1%, tačiau 16 MSS vis tiek buvo greitesnis 4/5 bandymų, todėl nauda nėra ribojama tik švariais kanalais. Kiekvienoje grupėje po vieną bandymą įvyko atsitraukimas dėl viešojo tinklo svyravimų, tačiau nuoseklaus pobūdžio nenustatyta.

#### n1→c1 siuntimosi krypties A/B bandymai (2026-11)

Siekiant išvengti krypties šališkumo, matuojant tik `push`, dar atliktas `msync pull` ir `rsync` demono siuntimosi palyginimas tarp tų pačių viešojo tinklo kompiuterių. Serveryje n1 buvo 132 MiB duomenų (128 MiB nespaudžiamas `rand.bin` + 1000 po 4 KiB failų), o klientas c1 kiekviename bandyme išvalydavo tikslinį katalogą ir parsisiųsdavo viską iš naujo; msync naudojo 4 UDP portus, rsync – vieną TCP kanalą. Kiekvieną variantą alternatyviai paleido po 3 bandymus, imant medianą; laikas apėmė proceso paleidimą ir įrašymą į diską.

| Atvejis                   | msync mediana | rsync mediana |  sparta |           msync realiai perduota |
| :--------------------- | ---------: | ---------: | ----: | -----------------------: |
| Visi 132 MiB           |    4846 ms |   14611 ms | 3,02x |                 138,5 MB |
| Tik 1000 mažų failų       |     953 ms |    9381 ms | 9,84x |                   4,2 MB |
| Kopija jau yra, nuotoliniu serveriu pakeistas 1 MiB |    1078 ms |    9860 ms | 9,15x | 1,86 MB (atnaudota 132,4 MB) |

Trys pastebėjimai:

1. Didelio failo visiško parsisiuntimo rezultatas stabiliai siekia apie 3 kartus: trijuose bandymuose msync užtruko 5129 / 4690 / 4846 ms, o rsync – 13325 / 14611 / 15105 ms; vienas nenormalus bandymas nepaveikė bendros išvados.
2. Mažų failų pranašumas atsiranda dėl kanalų nustatymo ir masinio indeksavimo: rsync daemon kiekviename bandyme turi iš naujo išvardyti failus ir dėl kiekvieno derėtis, o msync viena sesija parsisiunčia visą katalogo medį; 953 ms jau artima vietinio katalogo peržiūros ir 1000 `rename` operacijų minimaliam laikui.
3. 1 MiB pakeitimas perduoda tik 1,86 MB realiai perduodamų baitų, `reused_bytes=132414144` rodo, kad CDC failų dalijimas suveikė; nors rsync taip pat perduoda tik skirtumus, jam vis tiek reikia atlikti slenkamąjį 128 MiB patikrinimą, todėl 9,5 s daugiausia sugaišta vietiniame procesoriuje. Pirmasis 1574 ms bandymas buvo ilgesnis nei vėlesni 1078 / 1048 ms, nes pirmą kartą kuriamas blokų indeksas; stabilios būklės rezultatai turėtų būti vertinami pagal paskutinius du bandymus.

#### Atkūrimas

```bash
# Orientuota kelių kompiuterių matrica (vienkartinis diegimas, sugedę kanalai praleidžiami, o dalis rezultatų išsaugoma)
bun msync/bench/run_matrix.js

# Netns emuliacija vienoje mašinoje: 100 ms RTT, 1 % paketų praradimas, 4 prievadai
BIN=/path/to/linux/msync bash msync/bench/netns_sim.sh 100 1
```

> Nebaigti elementai: c1→n1 `s5_inc_mid` ir sea→n1 `s2`–`s5` nebaigti dėl kitame gale SSH laiko trūkumo; n1→sea rsync yra 30 s laiko trūkumo apatinė riba. Šie trūkumai neturi įtakos išvadai, kad „msync visais išmatuojamais atvejais veikia ne lėčiau už rsync“.
