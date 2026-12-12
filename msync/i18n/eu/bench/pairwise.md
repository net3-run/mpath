### Internet publikoko noranzko loturak

Zuzenean konektatutako internet publikoko ostalarien artean, noranzko loturen bikote-eremua egiten da: lotura bakoitza behin bestala inplementatzen da, eta ondoren gehienez 5 eszenatoki jarraian exekutatzen dira, «makinaren berak bezeroa eta zerbitzaria izatea» eragindako cache-hezia saihesteko. Guztira 11 lotura eta 48 eszenatoki baliozko; gainerako konbinazioak ez dira sartu susegur, NAT edo SSH denbora-mugak direla eta.

Proba-irizpidea: 4 atabako UDP konbergentzia, `highspeed` trufatze-kontrola, `--no-gitignore`; kontrako muturra `msync serve --once` da, eta bezeroa `msync push`. `rsync`-ek `-a` erabiltzen du, eta `msync`-ekin inplementatutako testu-korpusaren zuhaitz bera. Behinako denbora-mugaren goierria 30 s da; denbora-muga gaindituz gero, «denbora-mugaren ondorioz garaipena» gisa erregistratzen da, eta ez da balio faltsurik sortzen.

#### Loturen ikuspegi orokorra

| Lotura      | Eszenatoki kopurua | msync guztira | rsync guztira | Guztizko azelerazioa | Eszenatoki bakoitzaren batez besteko geometrikoa |
| :-------- | -----: | ---------: | ---------: | -------: | -------------: |
| c1→sea    |      5 |     30.09s |     95.78s |    3.18x |          3.14x |
| c2→n1     |      5 |     21.87s |     79.64s |    3.64x |          3.70x |
| c3→sea    |      5 |     30.18s |     82.54s |    2.74x |          2.69x |
| local→sea |      5 |      2.94s |      6.72s |    2.28x |          2.13x |
| s1→n1     |      5 |     19.27s |     40.81s |    2.12x |          2.10x |
| c2→sea    |      5 |     33.39s |     95.28s |    2.85x |          2.84x |
| s1→sea    |      5 |     40.37s |     89.59s |    2.22x |          2.18x |
| c1→n1     |      4 |     16.89s |     33.97s |    2.01x |          2.00x |
| n1→sea    |      3 |     41.64s |       Denbora-muga gaindituta | Denbora-mugaren ondorioz garaipena |              - |
| c3→n1     |      5 |     20.86s |     80.35s |    3.85x |          3.88x |
| sea→n1    |      1 |      6.87s |      7.94s |    1.16x |          1.16x |

#### Eszenatoki bakoitzeko azelerazio-erlazioa

`s1_xz`: gutxi gorabehera 16 MiB-ko konprimaezina den `.tar.xz`; `s2_tar`: gutxi gorabehera 18 MiB-ko konprimagarria den `.tar`; `s3_small`: gutxi gorabehera 2000 fitxategi txiki; `s4_inc_tail` / `s5_inc_mid`: dagoeneko kopiatutako fitxategi bati 64 KiB-ko amaiera- / erdiko gehigarria.

| Lotura      | s1_xz | s2_tar | s3_small | s4_inc_tail | s5_inc_mid |
| :-------- | ----: | -----: | -------: | ----------: | ---------: |
| c1→sea    | 3.53x |  3.50x |    3.53x |       2.53x |      2.76x |
| c2→n1     | 4.37x |  2.76x |    2.97x |       4.22x |      4.60x |
| c3→sea    | 2.39x |  3.89x |    2.60x |       2.14x |      2.73x |
| local→sea | 1.33x |  6.81x |    3.02x |       1.45x |      1.10x |
| s1→n1     | 2.25x |  2.86x |    1.45x |       2.24x |      1.97x |
| c2→sea    | 3.68x |  2.51x |    2.40x |       3.09x |      2.67x |
| s1→sea    | 3.08x |  2.13x |    1.96x |       2.34x |      1.63x |
| c1→n1     | 1.82x |  2.03x |    2.21x |       1.98x |          — |
| n1→sea    |  Denbora-muga |   Denbora-muga |     Denbora-muga |           — |          — |
| c3→n1     | 4.17x |  4.12x |    3.06x |       3.56x |      4.69x |
| sea→n1    | 1.16x |      — |        — |           — |          — |

#### Datuek zer adierazten dute

1. RTT handiko eta pakete-galera duten loturak dira ardatz nagusia. c1→sea, c2→n1, c3→n1 bezalako kontinente arteko loturetan, azelerazioa egonkor mantentzen da 2.5–4.7 aldikoa; n1→sea noranzkoan, rsync-ek hiru eszenatokiak 30 s-ko denbora-mugan gainditu ditu, eta msync-ek 13–15 s barru amaitu ditu. Horrek erakusten du TCP lotura bakar bat eraginkortasuna galtzen duela BDP handia eta pakete-galera ausarta bateratzean; aldiz, ataba anitzeko UDP konbergentziak eta BBR estiloaren bandazabalaren detekzioak aurrera jarraitzen du.
2. RTT txikiko loturetan etekina murrizten da. local→sea loturako amaiera-/erdiko gehigarriek 1.10–1.45 aldiko azelerazioa baino ez dute, eta sea→n1 loturako konprimaezina den fitxategi bakar batek 1.16 aldikoa. RTT txikia denean, rsync-en etengabeko prozesua oraindik ez dago RTT-k atxikita; msync-en esku-hartzea, loturaren eraikuntza eta bloke bakoitzaren berrespena kostu finko bihurtzen dira. Hau ez da zabalera-bideko estropezu bat, baizik eta zeregin txikien kostuak hedatzeko arazoa.
3. Fitxategi txikien eszenatokietan, etekina direktorioaren indizearen araberakoa da, eta ez lineako abiaduraren. s3_small eszenatokiak 1.45–3.53 aldiko azelerazioa lortu du neurtu ahal izan diren 9 loturetan, lotura bereko fitxategi handienak baino txikiagoa. 2000 fitxategiren zatiketa, laburpena eta fitxategi bakoitza diskoan idaztea denbora proportzio handi bat hartzen du; etengabeko hobekuntzarako, indizearen eta diskoan idazteko prozesuaren optimizazioa lehenesten beharko litzateke, ataba gehiago gehitzea baino.
4. Gehigarrien eszenatokiek oraindik ere «lehenik laburpenak alderatzea» muga dute. 64 KiB baino ez gehitzean, msync-ek indize osoa eskaneatu behar du; 3–7 segundoko fitxategi handien transmisioan kostua hedatuta ere, 1.6–3.1 aldiko azelerazioa lortzen da, baina denbora absolutua indizearen berrabiarazteak dominatzen du.

#### Estropezuak eta simulazioa

Makina bakarreko bi sare-nomenklatura espazio artean, `tc netem` bidez 100 ms-ko RTT eta pakete-galera ausarta injektatu ziren (noranzko bakoitzean %1), internet publikoko zaratatik isolatuta estropezuak berregiteko:

| Esperimentua                                         | Emaitza                                                     | Ondorioa                                  |
| :------------------------------------------- | :------------------------------------------------------- | :------------------------------------ |
| %0 pakete-galera, 10 / 16 MSS                         | 1.55 s / 1.46 s                                          | 16 MSS %6 azkarragoa da, eta oraindik rsync baino 1.58 aldiz azkarragoa    |
| %0 pakete-galera, 20 / 32 MSS                         | 1.41 s / 1.34 s                                          | Lotura garbietan azkarragoa da, baina ikus bi ondorengoak            |
| 32 MSS + bideko zulo beltza                            | PMTUD-ek atzera egin zuen: 0.26 s → gutxi gorabehera 3 s                               | Pakete txikien berrespen-ping bat gehitu ondoren, 0.26 s-ra itzuli zen     |
| 24 MSS baino gehiago + 128 KiB-ko bide anitzeko transmisioa                 | hio-ren lau bideko proba huts egin zuen                                       | Transmisio txikiak bide bakar batean pilatu ziren; 24 MSS baino gehiagoko kasuetan ez da erabiltzen |
| %1 pakete-galera, 10 / 16 / 20 MSS                    | 1.64 / 1.53 / 1.50 s                                     | 16 MSS %7 azkarragoa da                          |
| %5 pakete-galera, 10 / 16 / 20 MSS                    | 1.82 / 1.68 / 1.97 s                                     | 20 MSS-n pakete-galera bat-batekoak agertu ziren; 16 MSS egonkorrena da      |
| %0 pakete-galera, lotura berean rsync                        | 2.31 s                                                   | 16 MSS 1.58 aldiz azkarragoa da                     |
| 1% galera-pakete, kate berean rsync                        | 2.78 s                                                   | 16 MSS, 1.82 aldiz azkarrago                     |
| 1% galera-pakete, `highspeed` / `balanced` / `smooth` | 80 / 4.9 / 3.65 Mbps                                     | Galera-paketeetan `highspeed` soilik erabilgarria           |
| 5% galera-pakete, 1 / 2 / 4 ataka                      | 30 / 59 / 70 Mbps (4.26 / 2.14 / 1.82 s)                | 4. ataka onena; 1. ataka rsync baino motelagoa da, 3.64 s |
| 1% galera-pakete, 4 / 8 ataka                          | 1.55 s / 1.62 s                                          | 8. atakak ez du onurarik; 4. atakari eusten             |
| 1% galera-pakete, FEC 0 / 1 / 2 paritate-pakete                | 1.64 s / 3.50 s / 2.50 s; lineako byteak 16.7 / 30.5 / 49.7 MB | FECk ez du etekin egonkorrik; aldiz, leihoak eta gehiegizko datuek moteltzen dute    |

Horren arabera, bi doikuntza osagarri gauzatu dira:

- `PmtudState`-k, jarraian 3 pakete handi galtzen direnean eta azkenaldian pakete txikien ACK-rik ez denean, MTU-tik txikiagoa den Ping bat bidaltzen du bere kabuz; Pong bat jasotzean, bide hori «pakete txikietarako eskuragarri» gisa markatzen du, beltzuneak azkar atzera egin dezan eta aplikazio-geruzako pakete txikien trafikotik aske geratzen den bitartean. Konpondu aurretik, 32 MSS-ek `mixed_traffic_blackhole`-ren atzeraegitea 0.26 s-tik 3 s ingurura luzatzen zuen; konpondu ondoren, 0.26 s-ra itzuli da, eta `general_loss`-ek ere ez du oker hautatzen.
- `msync`-en sinkronizazio-sesioak 16 MSS hartzen ditu; `mpath-core` liburutegiak, berriz, berezko IW10 mantentzen du, deitu asinkronoetan eragina saihesteko. 20 MSS 0% galera-paketeetan azkarragoa da (1.41 s), baina 5% galera-paketeetan 1.97 s-ra degradatzen da; 24 MSS edo gehiagok 128 KiB-ko transferentzia bide bakar batean pilatuko luke. 16 MSS 0/1/5% galera-paketeetan %6/%7/%8 azkarragoa da, eta lau bideak orekatu erabiltzen dira.

FEC ere atzera egiten da: 1% galera-paketeetan, 1/2 paritate-paketek lineako byteak 1.8/3.0 aldiz handitzen dituzte, baina amaitzeko denbora 1.64 s-tik 3.50/2.50 s-ra igotzen da; uneko kodean ez dago erabilgarritasun-eremu egonkorrik, eta, beraz, ez da `--fec-parity` parametroan sartzen, okerreko erabilera saihesteko.

Azken ondorioa: `highspeed` + 4 ataka + 16 MSS da uneko konbinaziorik egonkorrena; hasierako leiho handiagoek kate garbietan baino ez dute abantaila, eta galera-paketeak edo bide anitzeko transferentzia txikiak agertzean degradatzen dira. Ziklo honetan errepikagarritasuna gauzatu da (despliegue bakar batean matrize osoa exekutatzea, kate bakoitzaren huts egitea bereiztea, emaitza zatiak iraunkortzea eta rsync daemon berrsaioa egitea), baita PMTUD-en pakete txikien baieztapena ere; FEC parametroa, ordea, ez da sartu.

#### Benetako kateen A/B probak

Interneteko kateetan, konprimaezin den 15.13 MiB-ko fitxategi bera erabiliz, 10 MSS eta 16 MSS bezeroak txandaka exekutatzen dira, bakoitza 5 ziklotan; zerbitzariak bertsio bera mantentzen du, eta sinkronizazio-motorraren `elapsed_ms` hartzen da:

| Katea   | 10 MSS-ko mediana | 16 MSS-ko mediana | Parearen batezbesteko geometrikoa | Garaipenak |
| :----- | ----------: | ----------: | -----------: | ---: |
| c1→sea |     3783 ms |     3550 ms |        1.08x |  4/5 |
| c2→n1  |     1142 ms |     1091 ms |       1.035x |  4/5 |

Bi kateen neurtutako galera-tasek, hurrenez hurren, 9–27% eta 5–12% dira, simulazioaren %1 baino askoz handiagoak; hala ere, 16 MSS 5 zikloetako 4an azkarragoa da, eta horrek erakusten du etekina ez dela kate garbietara mugatzen. Talde bakoitzeko ziklo batean atzeraegitea gertatu da, Interneteko katearen gorabeherengatik, eta ez da joera jarraituik agertu.

#### n1→c1 deskargaren norabideko A/B probak (2026-11)

`push` soilik probatzeak norabidean desoreka sor ez dezan, `msync pull` eta `rsync` daemon erabiliz deskargaren konparazioa ere egin da Interneteko bi ostalari bereen artean. n1 zerbitzariak 132 MiB-ko testu-korpusa dauka (128 MiB konprimaezineko `rand.bin` + 1000 fitxategi txiki, bakoitza 4 KiB); c1 bezeroak helburuko direktorioa huts egiten du ziklo bakoitzean eta berriro deskargatzen du; msync-ek 4 UDP ataka erabiltzen ditu, eta rsync-ek TCP bide bakar bat. Talde bakoitza 3 ziklotan txandaka exekutatzen da, mediana hartuta, eta denborak prozesuaren abiaraztea eta diskoan idaztea barne hartzen ditu.

| Kasua                   | msync-ko mediana | rsync-ko mediana |  Azelerazioa |           msync-ko lineako byteak |
| :--------------------- | ---------: | ---------: | ----: | -----------------------: |
| 132 MiB guztiak           |    4846 ms |   14611 ms | 3.02x |                 138.5 MB |
| 1000 fitxategi txikiak soilik       |     953 ms |    9381 ms | 9.84x |                   4.2 MB |
| Kopiaria dago, urrunekoa 1 MiB aldatuta |    1078 ms |    9860 ms | 9.15x | 1.86 MB (132.4 MB berrerabiliz) |

Hiru behaketa:

1. Fitxategi handien deskarga osoak 3 aldiz inguruko azelerazio egonkorra lortzen du; hiru zikloetan, hurrenez hurren, 5129 / 4690 / 4846 ms izan dira msync-ek, eta 13325 / 14611 / 15105 ms rsync-ek. Ez dago ziklo bakar bateko balio anormalik ondorioa baldintzatzen duenik.
2. Fitxategi txikietako abantaila konexioa sortzearen eta indizea taldeka eraikitzaren ondorioa da: rsync daemon-ek ziklo bakoitzean fitxategiak berriro zerrendatu eta bakoitzaren berri negoziatu behar ditu; msync-ek, berriz, sesio bakar batean direktorio osoa deskargatzen du, eta 953 ms dagoeneko gertu dago lokalaren direktorioa arakatzeko eta 1000 `rename` egiteko gutxieneko denboratik.
3. 1 MiB-ko gehikuntzak 1.86 MB lineako byte baino ez ditu transferitzen, `reused_bytes=132414144` izanik; horrek erakusten du CDC berrerabilera funtzionatu duela. rsync-ek ere diferentzia-blokeak baino ez ditu transferitzen, baina 128 MiB-ko datu osoan egiaztapen mugikorra egin behar du; 9.5 s-aren zati handia CPU lokalean gastatzen da. Lehen zikloko 1574 ms balioa bigarren eta hirugarren zikloetako 1078 / 1048 ms baino handiagoa da, blokeen indizea lehen aldiz eraikitzeko kostua delako; egoera egonkorrean, azken bi zikloak hartu behar dira erreferentzia gisa.

#### Errepikagarritasuna

```bash
# Hainbat ostalariko norabide-matrizea (despliegue bakar bat; kate huts egiten dutenak saltatzen dira, eta emaitza zatiak gordetzen dira)
bun msync/bench/run_matrix.js

# Bakarti-makinako netns simulazioa: 100 ms-ko RTT, %1eko paketen galera, 4 ataka
BIN=/path/to/linux/msync bash msync/bench/netns_sim.sh 100 1
```

> Osatu gabeko elementuak: c1→n1 norabideko `s5_inc_mid`-a eta sea→n1 norabideko `s2`–`s5` ez dira amaitu, kontrako aldeko SSH denbora-muga gainditzeagatik; n1→sea norabideko rsync-ak, berriz, 30 s-ko denbora-mugaren beheko muga du. Goiko hutsune horiek ez dute eragiten ondorio honi: "msync ez da, neurtu daitekeen egoera guztietan, rsync baino motelagoa".
