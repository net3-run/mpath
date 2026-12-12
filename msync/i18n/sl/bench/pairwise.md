### Usmerjene povezave javnega omrežja

Med javnimi gostitelji, ki se lahko neposredno povežejo, izvedemo parne meritve usmerjenih povezav: vsako povezavo namestimo ločeno, nato pa zaporedoma izvedemo največ 5 scenarijev, da se izognemo pristranskosti predpomnjenja, ki jo povzroči »ista naprava, ki hkrati deluje kot odjemalec in strežnik«. Skupaj je 11 povezav in 48 veljavnih scenarijev; preostale kombinacije niso vključene zaradi požarnih zidov, NAT-a ali časovnih omejitev SSH-ja.

Merilni pogoji: združevanje 4 vrat UDP, nadzor zgoščevanja `highspeed`, `--no-gitignore`; nasprotna stran uporablja `msync serve --once`, odjemalec pa `msync push`. `rsync` uporablja `-a` in isto že nameščeno drevo besedil kot `msync`. Največja časovna omejitev za eno izvedbo je 30 s; časovna omejitev se šteje kot »zmaga zaradi časovne omejitve«, vrednosti pa se ne ponarejajo.

#### Pregled povezav

| Povezava   | Št. scenarijev | Skupaj msync | Skupaj rsync | Skupno pospeševanje | Geometrijsko povprečje po scenarijih |
| :-------- | -----: | ---------: | ---------: | -------: | -------------: |
| c1→sea    |      5 |     30.09s |     95.78s |    3.18x |          3.14x |
| c2→n1     |      5 |     21.87s |     79.64s |    3.64x |          3.70x |
| c3→sea    |      5 |     30.18s |     82.54s |    2.74x |          2.69x |
| local→sea |      5 |      2.94s |      6.72s |    2.28x |          2.13x |
| s1→n1     |      5 |     19.27s |     40.81s |    2.12x |          2.10x |
| c2→sea    |      5 |     33.39s |     95.28s |    2.85x |          2.84x |
| s1→sea    |      5 |     40.37s |     89.59s |    2.22x |          2.18x |
| c1→n1     |      4 |     16.89s |     33.97s |    2.01x |          2.00x |
| n1→sea    |      3 |     41.64s |       časovna omejitev | zmaga zaradi časovne omejitve |              - |
| c3→n1     |      5 |     20.86s |     80.35s |    3.85x |          3.88x |
| sea→n1    |      1 |      6.87s |      7.94s |    1.16x |          1.16x |

#### Razmerja pospeševanja po scenarijih

`s1_xz`: približno 16 MiB nestlačljive datoteke `.tar.xz`; `s2_tar`: približno 18 MiB stlačljive datoteke `.tar`; `s3_small`: približno 2000 majhnih datotek; `s4_inc_tail` / `s5_inc_mid`: dodajanje 64 KiB dodatka na konec / v sredino že obstoječe kopije.

| Povezava   | s1_xz | s2_tar | s3_small | s4_inc_tail | s5_inc_mid |
| :-------- | ----: | -----: | -------: | ----------: | ---------: |
| c1→sea    | 3.53x |  3.50x |    3.53x |       2.53x |      2.76x |
| c2→n1     | 4.37x |  2.76x |    2.97x |       4.22x |      4.60x |
| c3→sea    | 2.39x |  3.89x |    2.60x |       2.14x |      2.73x |
| local→sea | 1.33x |  6.81x |    3.02x |       1.45x |      1.10x |
| s1→n1     | 2.25x |  2.86x |    1.45x |       2.24x |      1.97x |
| c2→sea    | 3.68x |  2.51x |    2.40x |       3.09x |      2.67x |
| s1→sea    | 3.08x |  2.13x |    1.96x |       2.34x |      1.63x |
| c1→n1     | 1.82x |  2.03x |    2.21x |       1.98x |          — |
| n1→sea    |  časovna omejitev |   časovna omejitev |     časovna omejitev |           — |          — |
| c3→n1     | 4.17x |  4.12x |    3.06x |       3.56x |      4.69x |
| sea→n1    | 1.16x |      — |        — |           — |          — |

#### Kaj kažejo podatki

1. Povezave z visoko RTT in izgubo paketov so glavno bojišče. Medcelinske povezave, kot so c1→sea, c2→n1 in c3→n1, stabilno dosegajo 2.5–4.7-kratno pospeševanje; v smeri n1→sea so se pri rsync vsi trije scenariji končali s časovno omejitvijo 30 s, medtem ko je msync še vedno zaključil v 13–15 s. To kaže, da ena sama povezava TCP ob sočasnem visokem BDP in naključni izgubi paketov že odpove, medtem ko združevanje več vrat UDP in zaznavanje pasovne širine v slogu BBR še vedno omogočata napredek.
2. Na povezavah z nizko RTT so koristi manjše. Pri dodatkih na konec / v sredino povezave local→sea je pospeševanje le 1.10–1.45-kratno, pri nestlačljivi enodatotečni prenosu povezave sea→n1 pa 1.16-kratno. Ko je RTT nizek, cevnji sistem rsync še ni omejen z RTT-jem, medtem ko postopki povezovanja, vzpostavljanja povezave in potrditve posameznih blokov pri msync predstavljajo stalne stroške; težava ni v prepustnosti, temveč v amortizaciji stroškov pri majhnih opravilih.
3. Scenariji z majhnimi datotekami so odvisni od indeksa imenika, ne pa od linijske hitrosti. Pri s3_small je pospeševanje na 9 merljivih povezavah 1.45–3.53-kratno, kar je manj kot pri večini velikih datotek na istih povezavah; razdelitev 2000 datotek na bloke, izračun povzetkov in zapisovanje datotek posamično zavzemata precejšen delež časa. Nadaljnje optimizacije bi morale najprej obravnavati cevovod za indeksiranje in zapisovanje, ne pa dodajati novih vrat.
4. Scenariji z inkrementalnimi prenosi so še vedno omejeni s postopkom »najprej primerjaj povzetek«. Če se doda le 64 KiB, mora msync še vedno pregledati celoten indeks; ob amortizaciji na prenos velikih datotek, ki traja 3–7 s, je pospeševanje še vedno 1.6–3.1-kratno, vendar absolutni čas že večinoma določa pregled indeksa.

#### Omejitve in simulacija

Med dvema omrežnima imenskima prostoroma na isti napravi z `tc netem` vnesemo RTT 100 ms in naključno izgubo paketov (po 1 % v vsako smer). Po izolaciji šumov javnega omrežja prepih ponovimo:

| Eksperiment                                      | Rezultat                                                     | Sklep                                  |
| :------------------------------------------- | :------------------------------------------------------- | :------------------------------------ |
| 0 % izgube, 10 / 16 MSS                          | 1.55 s / 1.46 s                                                | 16 MSS je 6 % hitrejši, vendar je še vedno 1.58-krat hitrejši od rsync |
| 0 % izgube, 20 / 32 MSS                          | 1.41 s / 1.34 s                                                | Na čisti povezavi je hitreje, vendar glejte naslednji dve preskusni vrstici            |
| 32 MSS + črna luknja na poti                      | PMTUD se zaradi vračanja zmanjša na 0.26 s → približno 3 s        | Po dodajanju potrditvenih pingov za majhne pakete se čas obnovi na 0.26 s     |
| Več kot 24 MSS + 128 KiB večpoti                 | Preskus s štirimi potmi hio ni uspel                            | Majhen prenos se zgošča na eno pot; nad 24 MSS se več poti ne uporabi |
| 1 % izgube, 10 / 16 / 20 MSS                     | 1.64 / 1.53 / 1.50 s                                           | 16 MSS je 7 % hitrejši                          |
| 5 % izgube, 10 / 16 / 20 MSS                     | 1.82 / 1.68 / 1.97 s                                           | Pri 20 MSS se pojavijo nenadne izgube paketov, 16 MSS je najstabilnejši      |
| 0 % izgube, rsync na isti povezavi               | 2.31 s                                                         | 16 MSS je 1.58-krat hitrejši                     |
| 1% izgube paketov, rsync na isti povezavi                        | 2,78 s                                                   | 16 MSS hitrejši za 1,82-krat                     |
| 1% izgube paketov, `highspeed` / `balanced` / `smooth` | 80 / 4,9 / 3,65 Mbps                                     | Pri izgubi paketov je na voljo samo `highspeed`           |
| 5% izgube paketov, 1 / 2 / 4 vrata                      | 30 / 59 / 70 Mbps (4,26 / 2,14 / 1,82 s)                | 4 vrata so optimalna; 1 vrata so že počasnejša od rsync 3,64 s |
| 1% izgube paketov, 4 / 8 vrat                          | 1,55 s / 1,62 s                                          | 8 vrat ne prinaša izboljšanja, obdržimo 4 vrata             |
| 1% izgube paketov, FEC 0 / 1 / 2 paritetnih paketov                | 1,64 s / 3,50 s / 2,50 s; bajtov na povezavi 16,7 / 30,5 / 49,7 MB | FEC ne prinaša stabilnih koristi, nasprotno pa ga upočasnjujeta okno in redundanca    |

Na podlagi tega sta bili izvedeni dve povezani spremembi:

- Ko `PmtudState` zazna tri zaporedne izgube velikih paketov in ni nedavnega ACK majhnih paketov, samodejno pošlje Ping, manjši od MTU; ob prejemu Pong to pot označi kot “majhni paketi dosegljivi”, da se črna luknja hitro povrne in ni več odvisna od prometa majhnih paketov na aplikacijski ravni. Pred popravkom je 32 MSS povzročilo, da se je povrnitev pri `mixed_traffic_blackhole` z 0,26 s podaljšala na približno 3 s, po popravku pa se vrne na 0,26 s in tudi `general_loss` ne bo napačno presojal.
- Sinhronizacijske seje `msync` uporabljajo 16 MSS, knjižnica `mpath-core` pa privzeto še vedno ohranja IW10, da ne vpliva na nesinhronizirane klicatelje. Pri 20 MSS je prenos ob 0-odstotni izgubi paketov hitrejši (1,41 s), ob 5-odstotni izgubi pa se upočasni na 1,97 s; pri 24 MSS ali več se celoten prenos 128 KiB stisne na eno samo pot. Pri 16 MSS je prenos ob 0-, 1- in 5-odstotni izgubi paketov hitrejši za 6, 7 oziroma 8 %, vse štiri poti pa se še vedno enakomerno uporabljajo.

Tudi pri FEC pride do poslabšanja: ob 1-odstotni izgubi paketov 1/2 paritetna paketa povečata količino bajtov v omrežju na 1,8/3,0-kratno vrednost, čas dokončanja pa se namesto tega podaljša z 1,64 s na 3,50/2,50 s. V trenutni kodi nima stabilnega območja uporabe, zato parametra `--fec-parity` ne vključujemo, da bi preprečili napačno uporabo.

Končni sklep: `highspeed` + 4 vrata + 16 MSS je trenutno najbolj stabilna kombinacija; večje začetno okno je prednost le na čistih povezavah, pri izgubi paketov ali majhnih prenosih prek več poti pa se poslabša. V tem krogu smo vzpostavili ponovljivost meritev (ena namestitev za celotno matriko, izolacija napak po posameznih povezavah, shranjevanje delnih rezultatov, ponovni poskusi rsync daemona) in potrditev majhnih paketov PMTUD; parametri FEC niso vključeni.

#### A/B na resničnih povezavah

Na javnih povezavah z isto 15.13 MiB nestisljivo datoteko izmenično izvajamo odjemalca 10 MSS in 16 MSS, po 5 krogov na skupino, strežnik ostane v isti različici; vzamemo `elapsed_ms` pogona za sinhronizacijo:

| Povezava | Mediana 10 MSS | Mediana 16 MSS | Seznanjena geometrijska sredina | Zmage |
| :----- | ----------: | ----------: | -----------: | ---: |
| c1→sea |     3783 ms |     3550 ms |        1.08x |  4/5 |
| c2→n1  |     1142 ms |     1091 ms |       1.035x |  4/5 |

Izmerjena izguba paketov na obeh povezavah je znašala 9–27 % oziroma 5–12 %, kar je precej več od 1 % v simulaciji, vendar je bila nastavitev 16 MSS še vedno hitrejša v 4/5 krogih, kar kaže, da koristi niso omejene na brezhibne povezave. V vsaki skupini je bil en krog s poslabšanim rezultatom, kar gre pripisati nihanjem javnega omrežja; stalnega trenda ni bilo.

#### n1→c1 smer pridobivanja A/B (2026-11)

Da bi se izognili pristranskosti smeri zaradi testiranja samo z `push`, smo z `msync pull` in demonom `rsync` na istem paru gostiteljev v javnem omrežju izvedli še primerjavo pridobivanja. Strežnik n1 hrani 132 MiB korpusa (128 MiB nestisljive datoteke `rand.bin` + 1000 majhnih datotek po 4 KiB), odjemalec c1 pa v vsakem krogu izprazni ciljni imenik in znova pridobi podatke; msync uporablja 4 vrata UDP, rsync pa eno povezavo TCP. Vsako skupino smo izmenično izvedli v 3 krogih in uporabili mediano; merjeni čas vključuje zagon procesa in zapis na disk.

| Scenarij | mediana msync | mediana rsync | pospešek | bajti msync po omrežju |
| :--------------------- | ---------: | ---------: | ----: | -----------------------: |
| Celotnih 132 MiB | 4846 ms | 14611 ms | 3.02x | 138.5 MB |
| Samo 1000 majhnih datotek | 953 ms | 9381 ms | 9.84x | 4.2 MB |
| Že obstaja kopija, oddaljeno spremenjeno za 1 MiB |    1078 ms |    9860 ms | 9.15x | 1.86 MB (ponovno uporabljenih 132.4 MB) |

Tri opažanja:

1. Poln prenos velikih datotek se stabilno giblje okoli 3-kratne hitrosti; trije poskusi so trajali 5129 / 4690 / 4846 ms, rsync pa 13325 / 14611 / 15105 ms, pri čemer nobena posamezna izstopajoča vrednost ni prevladala pri sklepu.
2. Prednost pri majhnih datotekah izhaja iz vzpostavljanja povezav in množičnega indeksiranja: rsync daemon mora v vsakem krogu znova našteti datoteke in se pogajati za vsako posebej, msync pa v eni seji prenese celotno drevo imenikov; 953 ms se že približuje spodnji meji lokalnega prehoda po imenikih in 1000 klicev `rename`.
3. Inkrement 1 MiB po omrežju prenese le 1.86 MB bajtov, `reused_bytes=132414144`, kar kaže, da je bila ponovna uporaba CDC učinkovita; čeprav tudi rsync prenaša le različne bloke, mora za 128 MiB še vedno izvajati drseče preverjanje, zato se 9.5 s porabi predvsem na lokalnem procesorju. Prvi krog je trajal 1574 ms, kar je več od zadnjih dveh krogov (1078 / 1048 ms), in sicer zaradi stroškov prve ponovne izgradnje indeksa blokov; pri stabilnem stanju je treba upoštevati zadnja dva kroga.

#### Ponovitev

```bash
# Usmerjena matrika z več gostitelji (namestitev enkrat, neuspešne povezave se preskočijo in delni rezultati se ohranijo)
bun msync/bench/run_matrix.js

# Simulacija netns na samostojnem stroju: 100 ms RTT, 1 % izgube paketov, 4 vrata
BIN=/path/to/linux/msync bash msync/bench/netns_sim.sh 100 1
```

> Nezaključeni predmeti: `s5_inc_mid` od c1→n1 ter `s2`–`s5` od sea→n1 nista bila dokončana zaradi časovnega prehoda SSH na nasprotni strani; rsync od n1→sea predstavlja spodnjo mejo s časovnim prekom 30 s. Te vrzeli ne vplivajo na sklep, da »msync v vseh merljivih scenarijih ni počasnejši od rsync«.
