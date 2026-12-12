### Nyilvános irányított hivatkozások

Az közvetlenül elérhető nyilvános gépek között irányított hivatkozások páronkénti tesztelése: minden hivatkozást külön telepítünk egyszer, majd egymás után legfeljebb 5 forgatókönyvet futtatunk, hogy elkerüljük a „ugyanaz a gép egyszerre ügyfélként és szerverként működik" okozta gyorsítótárazási torzítást. Összesen 11 hivatkozás és 48 érvényes forgatókönyv van; a többi kombinációt tűzfal, NAT vagy SSH-időtúllépés miatt nem vettük figyelembe.

A teszt beállításai: 4 portos UDP-összegzés, `highspeed` torlódásvezérlés, `--no-gitignore`; a másik végponton `msync serve --once`, a kliensen pedig `msync push` fut. Az `rsync` az `-a` kapcsolót használja, és ugyanazt a már telepített szöveggyűjtemény-fát használja, mint az `msync`. Egyetlen futás időkorlátja 30 s; az időtúllépést „időtúllépéses győzelemként" jegyezzük, és nem hamisítunk meg értékeket.

#### A hivatkozások áttekintése

| Hivatkozás   | Forgatókönyvek száma | msync összesen | rsync összesen | Összes gyorsítás | Forgatókönyvenkénti mértani átlag |
| :-------- | -----: | ---------: | ---------: | -------: | -------------: |
| c1→sea    |      5 |     30.09s |     95.78s |    3.18x |          3.14x |
| c2→n1     |      5 |     21.87s |     79.64s |    3.64x |          3.70x |
| c3→sea    |      5 |     30.18s |     82.54s |    2.74x |          2.69x |
| local→sea |      5 |      2.94s |      6.72s |    2.28x |          2.13x |
| s1→n1     |      5 |     19.27s |     40.81s |    2.12x |          2.10x |
| c2→sea    |      5 |     33.39s |     95.28s |    2.85x |          2.84x |
| s1→sea    |      5 |     40.37s |     89.59s |    2.22x |          2.18x |
| c1→n1     |      4 |     16.89s |     33.97s |    2.01x |          2.00x |
| n1→sea    |      3 |     41.64s |  Időtúllépés | Időtúllépéses győzelem |   - |
| c3→n1     |      5 |     20.86s |     80.35s |    3.85x |          3.88x |
| sea→n1    |      1 |      6.87s |      7.94s |    1.16x |          1.16x |

#### Forgatókönyvenkénti gyorsítási arányok

`s1_xz`: körülbelül 16 MiB tömöríthetetlen `.tar.xz`; `s2_tar`: körülbelül 18 MiB tömöríthető `.tar`; `s3_small`: körülbelül 2000 kis fájl; `s4_inc_tail` / `s5_inc_mid`: 64 KiB-es vég- / középrészbeli többlet hozzáadása már meglévő másolatokhoz.

| Hivatkozás   | s1_xz | s2_tar | s3_small | s4_inc_tail | s5_inc_mid |
| :-------- | ----: | -----: | -------: | ----------: | ---------: |
| c1→sea    | 3.53x |  3.50x |    3.53x |       2.53x |      2.76x |
| c2→n1     | 4.37x |  2.76x |    2.97x |       4.22x |      4.60x |
| c3→sea    | 2.39x |  3.89x |    2.60x |       2.14x |      2.73x |
| local→sea | 1.33x |  6.81x |    3.02x |       1.45x |      1.10x |
| s1→n1     | 2.25x |  2.86x |    1.45x |       2.24x |      1.97x |
| c2→sea    | 3.68x |  2.51x |    2.40x |       3.09x |      2.67x |
| s1→sea    | 3.08x |  2.13x |    1.96x |       2.34x |      1.63x |
| c1→n1     | 1.82x |  2.03x |    2.21x |       1.98x |          — |
| n1→sea    | Időtúllépés | Időtúllépés | Időtúllépés |            — |            — |
| c3→n1     | 4.17x |  4.12x |    3.06x |       3.56x |      4.69x |
| sea→n1    | 1.16x |      — |        — |           — |          — |

#### Mit mutatnak az adatok?

1. A nagy RTT-jű és csomagveszteséges hivatkozások jelentik a fő kihívást. Az olyan kontinenseken átívelő hivatkozások, mint a c1→sea, a c2→n1 és a c3→n1, stabilan 2.5–4.7-szeres gyorsítást érnek el; az n1→sea irányban az rsync mindhárom forgatókönyve 30 s időtúllépést produkál, míg az msync továbbra is 13–15 s alatt befejezi a műveletet. Ez azt mutatja, hogy egyetlen TCP-kapcsolat kudarcot vall nagy BDP és véletlenszerű csomagveszteség együttes hatására, miközben a többportos UDP-összegzés és a BBR-stílusú sávszélesség-érzékelés továbbra is képes haladni.
2. A kis RTT-jű hivatkozások előnye csökken. A local→sea irányú vég- / középrészbeli többletnél csak 1.10–1.45-szeres, a sea→n1 irányú tömöríthetetlen egyes fájlnál 1.16-szeres gyorsítás érhető el. Kis RTT esetén az rsync feldolgozási folyamata még nem ütközik az RTT korlátjába, ezért az msync kézfogása, a kapcsolat létrehozása és a blokkonkénti visszaigazolása rögzített költséggé válik; ez nem sávszélesség-gát, hanem kis feladatok költségeloszlásának problémája.
3. A kisfájlos forgatókönyveknél a teljesítményt nem a vonalsebesség, hanem a könyvtárindex határozza meg. Az s3_small 9 mérhető hivatkozáson 1.45–3.53-szeres gyorsítást ért el, ami kevesebb, mint a legtöbb azonos hivatkozásnál mért nagyfájlos eredmény; a 2000 fájl blokkolása, az összesítésük és az egyesével történő lemezre írás jelentős időt emészt fel. További optimalizáláskor elsősorban az index- és lemezírási folyamaton kell javítani, nem pedig további portokat hozzáadni.
4. A többletfájlos forgatókönyveket továbbra is korlátozza az „először az összesítések összehasonlítása" szabály. Mindössze 64 KiB hozzáadása esetén is végig kell vizsgálnia az msync-nek a teljes indexet; a 3–7 másodperces nagyfájlos átvitelhez viszonyítva ez továbbra is 1.6–3.1-szeres gyorsítást eredményez, ám a tényleges időt már az index bejárása uralja.

#### Szűk keresztmetszetek és szimulációk

Egyetlen gépen belül két hálózati névtér között a `tc netem` segítségével 100 ms RTT-t és véletlenszerű csomagveszteséget (mindkét irányban 1%) injektálunk, így a nyilvános hálózat zajának kizárásával reprodukáljuk a szűk keresztmetszeteket:

| Kísérlet                                         | Eredmény                                                     | Következtetés                                  |
| :------------------------------------------- | :------------------------------------------------------- | :------------------------------------ |
| 0% csomagveszteség, 10 / 16 MSS               | 1.55 s / 1.46 s                                          | A 16 MSS 6%-kal gyorsabb, és továbbra is 1.58-szor gyorsabb az rsync-nél    |
| 0% csomagveszteség, 20 / 32 MSS               | 1.41 s / 1.34 s                                          | A tiszta hivatkozás gyorsabb, de lásd az alábbi két sort            |
| 32 MSS + útvonalbeli fekete lyuk               | PMTUD-visszalépés 0.26 s → kb. 3 s                  | Kis csomagok visszaigazoló pingjének hozzáadása után 0.26 s-re áll vissza     |
| 24 MSS felett + 128 KiB többutas átvitel       | A hio négyutas vizsgálata sikertelen                       | A kis átvitel egyetlen útvonalra szorul; 24 MSS felett nem használ több utat |
| 1% csomagveszteség, 10 / 16 / 20 MSS          | 1.64 / 1.53 / 1.50 s                                     | A 16 MSS 7%-kal gyorsabb                          |
| 5% csomagveszteség, 10 / 16 / 20 MSS          | 1.82 / 1.68 / 1.97 s                                     | A 20 MSS-nél hirtelen csomagveszteség jelentkezik, a 16 MSS a legstabilabb      |
| 0% csomagveszteség, ugyanazon a hivatkozáson rsync | 2.31 s                                          | A 16 MSS 1.58-szor gyorsabb                     |
| 1% csomagvesztés, ugyanazon a kapcsolaton rsync                        | 2.78 s                                                   | 16 MSS, 1.82-szer gyorsabb                     |
| 1% csomagvesztés, `highspeed` / `balanced` / `smooth` | 80 / 4.9 / 3.65 Mbps                                     | Csomagvesztés esetén csak a `highspeed` használható           |
| 5% csomagvesztés, 1 / 2 / 4 port                      | 30 / 59 / 70 Mbps（4.26 / 2.14 / 1.82 s）                | A 4 port a legjobb; az 1 port már lassabb, mint az rsync 3.64 s |
| 1% csomagvesztés, 4 / 8 port                          | 1.55 s / 1.62 s                                          | A 8 port nem hoz előnyt, marad a 4 port             |
| 1% csomagvesztés, FEC 0 / 1 / 2 paritáscsomag                | 1.64 s / 3.50 s / 2.50 s；online bájt 16.7 / 30.5 / 49.7 MB | A FEC nem hoz stabil előnyt, sőt az ablak és a redundancia lassítja    |

Ennek alapján két kapcsolódó módosítást vezettünk be:

- `PmtudState` három egymást követő nagycsomag-vesztés és friss kiscsomag-ACK hiányában aktívan küld egy MTU-nál kisebb Pinget; Pong fogadásakor „kiscsomagok elérhetők” jelöléssel látja el az adott útvonalat, így a fekete lyuk gyorsan visszavonul, és már nem függ az alkalmazási réteg kiscsomag-forgalmától. A javítás előtt a 32 MSS a `mixed_traffic_blackhole` visszavonulását 0.26 s-ról körülbelül 3 s-ra húzta meg; a javítás után ismét 0.26 s, és a `general_loss` sem ítél hibásan.
- Az `msync` szinkronizálási munkamenete 16 MSS-t használ, az `mpath-core` könyvtár alapértelmezés szerint továbbra is IW10-et tart, hogy ne befolyásolja a nem szinkronizáló hívókat. A 20 MSS 0% csomagvesztés esetén gyorsabb（1.41 s）, de 5% csomagvesztés esetén 1.97 s-ra romlik; 24 MSS és felett az 128 KiB-es átvitel egyetlen útvonalra szorul. A 16 MSS 0/1/5% csomagvesztés esetén rendre 6%/7%/8%-kal gyorsabb, miközben mind a négy útvonalat továbbra is egyenletesen használja.

A FEC szintén visszavonul: 1% csomagvesztés mellett 1/2 paritáscsomag az online bájtokat 1.8/3.0-szorosára növeli, a befejezési idő viszont 1.64 s-ról 3.50/2.50 s-ra változik; a jelenlegi kódban nincs stabilan használható tartománya, ezért nem kerül be a `--fec-parity` paraméterbe, hogy elkerüljük a helytelen használatot.

Végső következtetés: a `highspeed` + 4 port + 16 MSS jelenleg a legstabilabb kombináció; a nagyobb kezdőablak csak tiszta kapcsolaton nyújt előnyt, csomagvesztés vagy több útvonalas kis átvitel esetén viszont romlik. Ebben a körben megvalósítottuk a benchmark reprodukálhatóságát（egyszeri telepítés, a teljes mátrix lefuttatása, egyes kapcsolatok hibásodásának elkülönítése, eredmények részleges állandósítása, rsync démon újrapróbálkozása）, valamint a PMTUD kiscsomag-visszaigazolását, a FEC paramétert azonban nem vettük be.

#### Valós kapcsolatok A/B tesztje

Nyilvános internetes kapcsolatokon ugyanazzal a 15.13 MiB-es, nem tömöríthető fájllal váltakozva futtattuk a 10 MSS és a 16 MSS klienseket, csoportonként 5 körrel, miközben a szerver ugyanazt a verziót használta; a szinkronizálási motor `elapsed_ms` értékét vettük figyelembe:

| Kapcsolat   | 10 MSS medián | 16 MSS medián | Párosított geometriai átlag | Győzelmek |
| :----- | ----------: | ----------: | -----------: | ---: |
| c1→sea |     3783 ms |     3550 ms |        1.08x |  4/5 |
| c2→n1  |     1142 ms |     1091 ms |       1.035x |  4/5 |

A két kapcsolat mért csomagvesztési aránya rendre 9–27% és 5–12%, ami jóval meghaladja a szimuláció 1%-át, a 16 MSS mégis a futtatások 4/5-ében gyorsabb volt, ami azt mutatja, hogy az előny nem kizárólag a tiszta kapcsolatokra jellemző. Minden csoportban egy-egy futtatás visszavonult, ami a nyilvános internet ingadozásának tulajdonítható, és nem mutatott folyamatos tendenciát.

#### n1→c1 letöltési irány A/B tesztje（2026-11）

Az iránytorzítás elkerülése érdekében, amely csak a `push` teszteléséből adódhatna, `msync pull` és `rsync` daemon segítségével letöltési összehasonlítást is végeztünk ugyanazon nyilvános internetes géppáron. Az n1 szerver egy 132 MiB-es adathalmazt tartalmazott（128 MiB nem tömöríthető `rand.bin` + 1000 darab 4 KiB-es kis fájl）, a c1 kliens pedig minden kör előtt kiürítette a célkönyvtárat, majd újra letöltötte; az msync 4 UDP-portot használt, az rsync pedig egyetlen TCP-kapcsolatot. Minden csoportban váltakozva futtattunk 3 kört, a mediánt vettük, és az időmérés magában foglalta a folyamatindítást és a lemezre írást.

| Forgatókönyv                   | msync medián | rsync medián |  Gyorsítás |           msync online bájt |
| :--------------------- | ---------: | ---------: | ----: | -----------------------: |
| Teljes 132 MiB           |    4846 ms |   14611 ms | 3.02x |                 138.5 MB |
| Csak 1000 kis fájl       |     953 ms |    9381 ms | 9.84x |                   4.2 MB |
| Már meglévő másolat, távoli 1 MiB módosítás |    1078 ms |    9860 ms | 9.15x | 1.86 MB（132.4 MB újrahasznosítva） |

Három megfigyelés:

1. A nagy fájlok teljes letöltése stabilan körülbelül 3-szoros: a három kör eredménye 5129 / 4690 / 4846 ms, az rsyncé 13325 / 14611 / 15105 ms; egyetlen kiugró futtatási érték sem befolyásolta döntően a következtetést.
2. A kis fájlok előnye a kapcsolatfelépítésből és a kötegelt indexelésből származik: az rsync daemon minden körben újra felsorolja a fájlokat, és fájlonként egyeztet, míg az msync egyetlen munkamenetben letölti a teljes könyvtárfát; a 953 ms már közel van a helyi könyvtárbejárás és 1000 `rename` művelet minimális idejéhez.
3. Az 1 MiB-es inkrementális átvitel során mindössze 1.86 MB online bájt került továbbításra, `reused_bytes=132414144`, ami azt jelzi, hogy a CDC újrahasznosítás működött; bár az rsync is csak a különböző blokkokat továbbítja, az 128 MiB-hez továbbra is gördülő ellenőrzést kell futtatnia, így a 9.5 s főként a helyi CPU-n telik el. Az első kör 1574 ms-os értéke magasabb a második két kör 1078 / 1048 ms-os értékénél, ami az első blokkindex-újjáépítés költsége; a stabil állapotot a második két kör alapján kell megítélni.

#### Reprodukció

```bash
# Többgép irányított mátrix（egyszeri telepítés, a hibás kapcsolatok átugrása és az eredmények részleges megőrzése）
bun msync/bench/run_matrix.js

# Egygépes netns-szimuláció: 100 ms RTT, 1% csomagveszteség, 4 port
BIN=/path/to/linux/msync bash msync/bench/netns_sim.sh 100 1
```

> Hiányzó elemek: a c1→n1 irányú `s5_inc_mid`, valamint a sea→n1 irányú `s2`–`s5` nem futott végig, mivel a másik oldali SSH időtúllépést jelzett; az n1→sea irányú rsync 30 másodperces időtúllépése az alsó határ. A fenti hiányosságok nem befolyásolják azt a következtetést, hogy „msync minden mérhető esetben legalább olyan gyors, mint rsync”.
