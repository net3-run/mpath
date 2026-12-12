### Lidhje të orientuara në internetin publik

Ndër hostet publike që lidhen drejtpërdrejt, kryhen teste me çifte lidhjesh të orientuara: çdo lidhje vendoset veçmas një herë, pastaj ekzekutohen deri në 5 skenarë në mënyrë të radhitur, për të shmangur shtrembërimet e memorieve kur "e njëjta makine shërben njëherësh si klient dhe si shërbues". Janë gjithsej 11 lidhje dhe 48 skenarë të vlefshëm; kombinimet e tjera nuk u përfshinë për shkak të mureve zjarrmarrëse, NAT-it ose skadimit të SSH-së.

Kriteret e testimit: agregim UDP me 4 porta, kontrolli i ngopjes `highspeed`, `--no-gitignore`; skaji tjetër përdor `msync serve --once`, klienti përdor `msync push`. `rsync` përdor `-a` dhe të njëjtën pemë korpusi të vendosur si `msync`. Kufiri i skadimit për çdo ekzekutim është 30 s; skadimi shënohet si "fitore me skadim", nuk fabrikohen vlera.

#### Përmbledhje e lidhjeve

| Lidhja      | Numri i skenarëve | Gjithsej msync | Gjithsej rsync | Përshpejtim i përgjithshëm | Mesatarja gjeometrike sipas skenarit |
| :-------- | -----: | ---------: | ---------: | -------: | -------------: |
| c1→sea    |      5 |     30.09s |     95.78s |    3.18x |          3.14x |
| c2→n1     |      5 |     21.87s |     79.64s |    3.64x |          3.70x |
| c3→sea    |      5 |     30.18s |     82.54s |    2.74x |          2.69x |
| local→sea |      5 |      2.94s |      6.72s |    2.28x |          2.13x |
| s1→n1     |      5 |     19.27s |     40.81s |    2.12x |          2.10x |
| c2→sea    |      5 |     33.39s |     95.28s |    2.85x |          2.84x |
| s1→sea    |      5 |     40.37s |     89.59s |    2.22x |          2.18x |
| c1→n1     |      4 |     16.89s |     33.97s |    2.01x |          2.00x |
| n1→sea    |      3 |     41.64s |       Skadim kohe | Fitore me skadim |              - |
| c3→n1     |      5 |     20.86s |     80.35s |    3.85x |          3.88x |
| sea→n1    |      1 |      6.87s |      7.94s |    1.16x |          1.16x |

#### Raportet e përshpejtimit sipas skenarit

`s1_xz`: rreth 16 MiB i pacipërshkueshëm `.tar.xz`; `s2_tar`: rreth 18 MiB i kompresueshëm `.tar`; `s3_small`: rreth 2000 skedarë të vegjël; `s4_inc_tail` / `s5_inc_mid`: shtojnë 64 KiB në fund / në mes të një kopjeje ekzistuese.

| Lidhja      | s1_xz | s2_tar | s3_small | s4_inc_tail | s5_inc_mid |
| :-------- | ----: | -----: | -------: | ----------: | ---------: |
| c1→sea    | 3.53x |  3.50x |    3.53x |       2.53x |      2.76x |
| c2→n1     | 4.37x |  2.76x |    2.97x |       4.22x |      4.60x |
| c3→sea    | 2.39x |  3.89x |    2.60x |       2.14x |      2.73x |
| local→sea | 1.33x |  6.81x |    3.02x |       1.45x |      1.10x |
| s1→n1     | 2.25x |  2.86x |    1.45x |       2.24x |      1.97x |
| c2→sea    | 3.68x |  2.51x |    2.40x |       3.09x |      2.67x |
| s1→sea    | 3.08x |  2.13x |    1.96x |       2.34x |      1.63x |
| c1→n1     | 1.82x |  2.03x |    2.21x |       1.98x |          — |
| n1→sea    |  Skadim kohe |   Skadim kohe |     Skadim kohe |           — |          — |
| c3→n1     | 4.17x |  4.12x |    3.06x |       3.56x |      4.69x |
| sea→n1    | 1.16x |      — |        — |           — |          — |

#### Çfarë tregojnë të dhënat

1. Lidhjet me RTT të lartë dhe humbje pakicash janë fusha kryesore e betejës. Lidhjet ndërkontinentale si c1→sea, c2→n1, c3→n1 qëndrojnë qëndrueshëm në 2.5–4.7 herë; në drejtimin n1→sea, të tre skenarët e rsync skaduan pas 30 s, ndërsa msync përfundoi ende brenda 13–15 s, duke treguar se një lidhje e vetme TCP tashmë dështon kur BDP-ja e lartë ndërthuret me humbje të rastësishme pakicash, ndërsa agregimi UDP me shumë porta + zbulimi i brezit të ngjashëm me BBR vazhdojnë të përparojnë.
2. Përfitimet në lidhjet me RTT të ulët ngushtohen. Shtesat në fund / në mes për local→sea janë vetëm 1.10–1.45 herë, skedari i vetëm i pacipërshkueshëm për sea→n1 është 1.16 herë. Kur RTT-ja është e ulët, pipeline-i i rsync nuk është ende i penguar nga RTT-ja; dërgimi, krijimi i lidhjes dhe konfirmimi i çdo blloku nga msync bëhen kosto fikse; ky nuk është pengesë në prodhimtarinë, por problem amortizimi për detyra të vogla.
3. Skenari me skedarë të vegjël varet nga indeksi i direktorisë, jo nga shpejtësia e linjës. s3_small në 9 lidhjet e testueshme është 1.45–3.53 herë, më i ulët se shumica e skedarëve të mëdhenj në të njëjtat lidhje; ndarja në blloqe, gjenerimi i përmbledhjeve dhe shkrimi i veçuar i 2000 skedarëve zënë një pjesë të konsiderueshme; optimizimet e mëtejshme duhet t'i japin përparësi pipeline-it të indeksimit/shkrimit, jo shtimit të më shumë porteve.
4. Skenarët incrementalë mbeten të kufizuar nga "krahasimi i parë i përmbledhjeve". Kur shtohen vetëm 64 KiB, msync duhet ende të skanojë të gjithë indeksin; pas amortizimit mbi transmetime 3–7 sekondash të skedarëve të mëdhenj, përshpejtimi mbetet 1.6–3.1 herë, por koha absolute dominohet nga kalimi përmes indeksit.

#### Pengesat dhe simulimi

Ndërmjet dy hapësirave të emrave të rrjetit në një makine të vetme, u injektuan 100 ms RTT dhe humbje e rastësishme pakicash (1% në secilin drejtim) me `tc netem`, duke izoluar zhurmën e internetit publik dhe riprodhuar pengesat:

| Eksperimenti                                         | Rezultati                                                     | Përfundimi                                  |
| :------------------------------------------- | :------------------------------------------------------- | :------------------------------------ |
| 0% humbje pakicash, 10 / 16 MSS                         | 1.55 s / 1.46 s                                          | 16 MSS është 6% më i shpejtë, ende 1.58 herë më i shpejtë se rsync    |
| 0% humbje pakicash, 20 / 32 MSS                         | 1.41 s / 1.34 s                                          | Lidhjet pa ndryshime janë më të shpejta, por shihni dy rreshtat e mëposhtëm            |
| 32 MSS + vrimë e zezë në rrugë                            | Kthimi i PMTUD-së 0.26 s → rreth 3 s                               | Pas shtimit të ping-ut konfirmues për pakicat e vogla, u rikthye në 0.26 s     |
| Mbi 24 MSS + 128 KiB me shumë rrugë                 | Testi me 4 rrugë hio dështoi                                       | Transmetimet e vogla grumbullohen në një rrugë; mbi 24 MSS nuk përdoren rrugë të shumta |
| 1% humbje pakicash, 10 / 16 / 20 MSS                    | 1.64 / 1.53 / 1.50 s                                     | 16 MSS është 7% më i shpejtë                          |
| 5% humbje pakicash, 10 / 16 / 20 MSS                    | 1.82 / 1.68 / 1.97 s                                     | 20 MSS pëson humbje të papritur pakicash; 16 MSS është më i qëndrueshmi      |
| 0% humbje pakicash, rsync në të njëjtën lidhje                        | 2.31 s                                                   | 16 MSS është 1.58 herë më i shpejtë                     |
| 1% humbim paketi, rrugë e njëjtë rsync        | 2.78 s                                                   | 16 MSS më i shpejtë 1.82 herë         |
| 1% humbim paketi, `highspeed` / `balanced` / `smooth` | 80 / 4.9 / 3.65 Mbps | Vetëm `highspeed` është i përdorueshëm me humbim paketi |
| 5% humbim paketi, 1 / 2 / 4 porta            | 30 / 59 / 70 Mbps (4.26 / 2.14 / 1.82 s)                 | 4 porta është më e mira; 1 porta është më ngadalë se rsync 3.64 s |
| 1% humbim paketi, 4 / 8 porta                | 1.55 s / 1.62 s                                          | 8 porta nuk jep përfitim, ruajmë 4 porta |
| 1% humbim paketi, FEC 0 / 1 / 2 pakete pariteti | 1.64 s / 3.50 s / 2.50 s; byte në linjë 16.7 / 30.5 / 49.7 MB | FEC nuk jep përfitim të qëndrueshëm, përkundrazi ngadalësohet nga dritarja dhe redundanca |

Sipas kësaj u zbatuan dy ndryshime shoqëruese:

- Kur `PmtudState` humbet 3 pakete të mëdalla radhazi dhe nuk ka ACK të një paketi të vogël të fundit, dërgon aktivisht një Ping më të vogël se MTU; kur merr Pong, e shënon atë rrugë si "i arritshëm me paketa të vogla", kështu që kthimi i shpejtë i zarrit të zi nuk varet më nga trafiku i paketeve të vogla në shtresën e aplikacionit. Para përsosjes, 32 MSS e shtyu kthimin e `mixed_traffic_blackhole` nga 0.26 s te rreth 3 s; pas përsosjes kthehet te 0.26 s, dhe `general_loss` nuk bën më gabim.
- Sesiioni i sinkronizimit të `msync` merr 16 MSS, biblioteka `mpath-core` ruaj IW10 si vlerë parazgjedhjeje për të shmangur ndikimin tek thirrësit joi sinkronizues. 20 MSS është më i shpejtë me 0% humbim (1.41 s), por me 5% humbim degrandon në 1.97 s; mbi 24 MSS, transferimi 128 KiB ngjitet në një rrugë. 16 MSS është 6%/7%/8% më i shpejtë me 0/1/5% humbim, dhe katër rrugët vazhdojnë të përdoren njëhtas.

FEC gjithashtu kthehet mbrapa: me 1% humbim, 1/2 paketa pariteti e shton byte-në në linjë në 1.8/3.0 herë, ndërsa koha e përfundimit kthehet nga 1.64 s te 3.50/2.50 s; në kodin e tanishëm nuk ka interval të qëndrueshëm përdorimi, prandaj nuk përfshihet argumenti `--fec-parity`, për të shmangur përdorim të gabuar.

Përfundim përfundimtar: `highspeed` + 4 porta + 16 MSS është kombinimi më i qëndrueshëm aktual; dritarje fillestare më e madhe përfiton vetëm në rrugë pa humbime, kur takon humbim paketi ose transferime të vogla shumërrugëshe, degrandon. Ky raund zbatoi ripërsëritshmëri bazë (një deploy për matricë të plotë, izolim dështimi për rrugë, ruajtje rezultatesh të pjesshme, riprovojë daemons rsync) dhe konfirmim paketash të vogla PMTUD, pa përfshirje argumentesh FEC.

#### A/B në rrugë reale

Në rrugë publike, me të njëjtin skedar 15.13 MiB të paprekshëm, ekzekutojmë në mënyrë alternative klientet 10 MSS dhe 16 MSS, 5 runde për çdo grup, shërbësi ruaj e njëjtën version, marrim `elapsed_ms` të motorit të sinkronizimit:

| Rruga  | 10 MSS mesiane | 16 MSS mesiane | Mesatar gjeometrik i çiftuar | Fitore |
| :----- | ----------: | ----------: | -----------: | ---: |
| c1→sea |     3783 ms |     3550 ms |        1.08x |  4/5 |
| c2→n1  |     1142 ms |     1091 ms |       1.035x |  4/5 |

Norma e humbjes së matur në dy rrugë është 9–27% dhe 5–12%, shumë më lart se 1% e simuluar, por 16 MSS ende është më i shpejtë në 4/5 runde, që tregon se përfitimi nuk është ekskluziv për rrugë pa humbime. Çdo grup ka një rund me kthim, i cili përket goditjeje publike, pa tendencë të vazhdueshme.

#### A/B drejtimi tërheqje n1→c1 (2026-11)

Për të shmangur devijim drejtimi nga matja vetëm `push`, bëjmë përsëri krahasim tërheqjeje me `msync pull` dhe daemon-in e `rsync` në të njëjtën çifte hostesh publike. Shërbësi n1 mban korpus 132 MiB (128 MiB i paprekshëm `rand.bin` + 1000 skedarë 4 KiB të vegjël), klienti c1 pastron drejtorinë synimë para secilës runde dhe e tërheq përsëri; msync shkon me 4 porta UDP, rsync me një TCP. Çdo grup ekzekutohet në mënyrë alternative 3 runde, merret mesiana, matja përfshin nisjen e procesit dhe shkrimin në disk.

| Scenari                | msync mesiane | rsync mesiane |  Shpejtësim |   msync byte në linjë |
| :--------------------- | ---------: | ---------: | ----: | -----------------------: |
| Plotë 132 MiB          |    4846 ms |   14611 ms | 3.02x |                 138.5 MB |
| Vetëm 1000 skedarë të vegjël |     953 ms |    9381 ms | 9.84x |                   4.2 MB |
| Kopje ekzistuese, ndryshim 1 MiB në distancë |    1078 ms |    9860 ms | 9.15x | 1.86 MB (ri-përdorur 132.4 MB) |

Tre vëzhgime:

1. Tërheqja plotë e skedarit të madh është e qëndrueshme rreth 3 herë, tri runde me 5129 / 4690 / 4846 ms, rsync me 13325 / 14611 / 15105 ms, pa vlerë të jashtëzakonshme në një rund që udhëheq përfundimin.
2. Avantazhi i skedarëve të vegjël vjen nga krijimi i lidhjes dhe indeksimi në grupe: daemon-i i rsync çdo rund ripunon enumerimin dhe negociimin skedar për skedar, msync me një sesion tërheq të gjithë drurin e drejtorisë, 953 ms është afër kufirit të anasjelljes së drejtorisë lokale dhe 1000 `rename`.
3. 1 MiB inkremental dërgon vetëm 1.86 MB byte në linjë, `reused_bytes=132414144`, që tregon se ripërdorimi CDC është efektiv; rsync edhe vetëm dërgon blloqe të ndryshuara, por ende duhet të bëjë kontroll rrotullues për 128 MiB, 9.5 s kalohet kryesisht në CPU lokale. Rundi i parë 1574 ms është më i lartë se dy rundet e mëvonshme 1078 / 1048 ms, kjo është kostoja e ndërtimit të parë të indeksit të blloqeve, gjendja e qëndrueshme duhet të shihet te dy rundet e fundit.

#### Ripërsëritje

```bash
# Matricë me drejtim multi-host (deploy njëherë, rrugët e dështuara anash, ruhen rezultatet e pjesshme)
bun msync/bench/run_matrix.js

# Simulim netns lokal: 100 ms RTT, 1% humbje paketash, 4 porta
BIN=/path/to/linux/msync bash msync/bench/netns_sim.sh 100 1
```

> Pika të papërfunduara: `s5_inc_mid` për c1→n1 dhe `s2`–`s5` për sea→n1 nuk u përfunduan për shkak të skadimit të SSH-së në anën tjetër; rsync për n1→sea u kufizua poshtë nga skadimi prej 30 s. Mungesat e mësipërme nuk ndikojnë në përfundimin se "msync nuk është më i ngadaltë se rsync në asnjë skenar të matshëm".
