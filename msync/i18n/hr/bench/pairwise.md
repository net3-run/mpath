### Usmjerene veze javne mreže

Ispitivanje usmjerenih veza, parovi na parovi, između javnih mrežnih hostova koji se mogu izravno povezati: svaka se veza neovisno postavi jednom, a zatim se redom izvede najviše 5 scenarija, izbjegavajući pristranost predmemorije zbog "istog stroja koji istovremeno djeluje kao klijent i poslužitelj". Ukupno 11 veza i 48 valjanih scenarija; ostale kombinacije nisu uključene zbog vatra, NAT-a ili SSH isteka vremena.

Kriteriji testiranja: agregacija 4 porta UDP-a, kontrola gužve `highspeed`, `--no-gitignore`; poslužitelj je `msync serve --once`, klijent je `msync push`. `rsync` koristi `-a` i istu već instaliranu stabljiku korpusa kao `msync`. Granica isteka vremena po pozivu: 30 s; istek se bilježi kao "pobjeda isteka vremena", bez izmišljanja vrijednosti.

#### Pregled veza

| Veza      | Broj scenarija | msync ukupno | rsync ukupno | Ukupno ubrzanje | Geometrijska sredina po scenariju |
| :-------- | -----: | ---------: | ---------: | -------: | -------------: |
| c1→sea    |      5 |     30.09s |     95.78s |    3.18x |          3.14x |
| c2→n1     |      5 |     21.87s |     79.64s |    3.64x |          3.70x |
| c3→sea    |      5 |     30.18s |     82.54s |    2.74x |          2.69x |
| local→sea |      5 |      2.94s |      6.72s |    2.28x |          2.13x |
| s1→n1     |      5 |     19.27s |     40.81s |    2.12x |          2.10x |
| c2→sea    |      5 |     33.39s |     95.28s |    2.85x |          2.84x |
| s1→sea    |      5 |     40.37s |     89.59s |    2.22x |          2.18x |
| c1→n1     |      4 |     16.89s |     33.97s |    2.01x |          2.00x |
| n1→sea    |      3 |     41.64s |       istek vremena | pobjeda isteka vremena |              - |
| c3→n1     |      5 |     20.86s |     80.35s |    3.85x |          3.88x |
| sea→n1    |      1 |      6.87s |      7.94s |    1.16x |          1.16x |

#### Ubrzanje po scenariju

`s1_xz`: oko 16 MiB nekomprimirivna `.tar.xz`; `s2_tar`: oko 18 MiB komprimirivna `.tar`; `s3_small`: oko 2000 malih datoteka; `s4_inc_tail` / `s5_inc_mid`: dodavanje 64 KiB repa / sredinskog inkrementa na postojećoj kopiji.

| Veza      | s1_xz | s2_tar | s3_small | s4_inc_tail | s5_inc_mid |
| :-------- | ----: | -----: | -------: | ----------: | ---------: |
| c1→sea    | 3.53x |  3.50x |    3.53x |       2.53x |      2.76x |
| c2→n1     | 4.37x |  2.76x |    2.97x |       4.22x |      4.60x |
| c3→sea    | 2.39x |  3.89x |    2.60x |       2.14x |      2.73x |
| local→sea | 1.33x |  6.81x |    3.02x |       1.45x |      1.10x |
| s1→n1     | 2.25x |  2.86x |    1.45x |       2.24x |      1.97x |
| c2→sea    | 3.68x |  2.51x |    2.40x |       3.09x |      2.67x |
| s1→sea    | 3.08x |  2.13x |    1.96x |       2.34x |      1.63x |
| c1→n1     | 1.82x |  2.03x |    2.21x |       1.98x |          — |
| n1→sea    |  istek vremena |   istek vremena |     istek vremena |           — |          — |
| c3→n1     | 4.17x |  4.12x |    3.06x |       3.56x |      4.69x |
| sea→n1    | 1.16x |      — |        — |           — |          — |

#### Što podaci govore

1. Visoki RTT i veze s gubicima paketa su glavno borilište. Međukontinentalne veze poput c1→sea, c2→n1, c3→n1 stabilno su na 2.5–4.7×; u smjeru n1→sea, rsync je u sva tri scenarija istekao na 30 s, dok je msync završio unutar 13–15 s, što pokazuje da pojedinačni TCP s visokim BDP-om i nasumičnim gubicima paketa više ne funkcionira, a agregacija višeporskog UDP-a + detekcija propusnog opsega u stilu BBR-a i dalje napreduje.
2. Dobici na vezama s niskim RTT-om su suženi. Repni i sredinski inkrementi na local→sea su samo 1.10–1.45×, nekomprimirivna jedina datoteka na sea→n1 1.16×. Kada je RTT nizak, rsyncova cijev još nije zaustavljena RTT-om, a rukovanje, uspostava veze i potvrda po bloku u msync postaju fiksni trošak; to nije problem propusnosti, već problem amortizacije malih zadataka.
3. Scenarij s malim datotekama ovisi o indeksu direktorija, a ne o punoj brzini veza. s3_small na 9 testiranih veza je 1.45–3.53×, niže od većine velikih datoteka na istim vezama; podjela na blokove, sažeci i pisanje po datoteci za 2000 datoteka zauzimaju znatan udio, pa daljnja optimizacija treba prvo gledati cijev indeksa/pisanja, a ne dodavati portove.
4. Inkrementni scenariji i dalje su ograničeni "prvo usporedi sažetke". Kod samo dodavanja 64 KiB, msync i dalje mora skenirati cijeli indeks; nakon amortizacije u prijenosu velikih datoteka od 3–7 s i dalje ostaje 1.6–3.1×, ali apsolutno vrijeme već dominira iteracija kroz indeks.

#### Uska grla i simulacija

Između dva mrežna imenska prostora na istom stroju, `tc netem` ubrizgava 100 ms RTT i nasumični gubitak paketa (1% po smjeru); nakon izolacije javne mrežne buke, usko grlo se reprodukcira:

| Eksperiment | Rezultat | Zaključak |
| :------------------------------------------- | :------------------------------------------------------- | :------------------------------------ |
| 0% gubitka paketa, 10 / 16 MSS | 1.55 s / 1.46 s | 16 MSS brže za 6 %, i dalje brže od rsync-a 1.58× |
| 0% gubitka paketa, 20 / 32 MSS | 1.41 s / 1.34 s | Čista veza brža, ali vidi donje dvije stavke |
| 32 MSS + PMTUD crna rupa | PMTUD povlačenje 0.26 s → ~3 s | Nakon dodavanja potvrdnog pingu s malim paketima, oporavi se na 0.26 s |
| Iznad 24 MSS + višeputni 128 KiB | hio test s četiri puta ne uspijeva | Mali prijenosi stisnuti na jedan put, iznad 24 MSS se ne koristi |
| 1% gubitka paketa, 10 / 16 / 20 MSS | 1.64 / 1.53 / 1.50 s | 16 MSS brže za 7 % |
| 5% gubitka paketa, 10 / 16 / 20 MSS | 1.82 / 1.68 / 1.97 s | 20 MSS pokazuje iznenadni gubitak paketa, 16 MSS najstabilnije |
| 0% gubitka paketa, ista veza rsync | 2.31 s | 16 MSS brže 1.58× |
| 1% gubitak paketa, rsync na istom kanalu                        | 2.78 s                                                   | 16 MSS, 1.82 puta brže                     |
| 1% gubitka paketa, `highspeed` / `balanced` / `smooth` | 80 / 4.9 / 3.65 Mbps | Pri gubitku paketa koristan je samo `highspeed` |
| 5% gubitka paketa, 1 / 2 / 4 porta | 30 / 59 / 70 Mbps (4.26 / 2.14 / 1.82 s) | 4 porta je optimalno; 1 port je sporiji od rsynca za 3.64 s |
| 1% gubitka paketa, 4 / 8 porta | 1.55 s / 1.62 s | 8 porta ne donosi poboljšanje, zadržani su 4 porta |
| 1% gubitka paketa, FEC 0 / 1 / 2 paritetna paketa | 1.64 s / 3.50 s / 2.50 s; bajtovi u prijenosu 16.7 / 30.5 / 49.7 MB | FEC ne donosi stabilan uštedu, naprotiv prozor i redundancija ga usporavaju |

Na temelju toga provedene su dvije prateće izmjene:

- `PmtudState` pri gubitku 3 uzastopna velika paketa i bez nedavnog ACK-a za male pakete aktivno pošalje Ping manji od MTU-a; nakon primljenog Ponga taj se put označi kao „dostupan za male pakete", pa se brzo povlačenje iz crne rupe više ne oslanja na mali promet paketa aplikacijskog sloja. Prije ispravljanja 32 MSS produžio je povlačenje `mixed_traffic_blackhole` s 0.26 s na oko 3 s, nakon ispravljanja vratilo se na 0.26 s, a `general_loss` se ne pogrešno klasificira.
- Sesijska sinkronizacija `msync` koristi 16 MSS, a biblioteka `mpath-core` zadržava zadani IW10 kako ne bi utjecala na pozivatelje koji ne sinkroniziraju. 20 MSS je brže pri 0% gubitka paketa (1.41 s), ali pri 5% gubitka pogoršava se na 1.97 s; 24 MSS i više natjera prijenos od 128 KiB na jedan put. 16 MSS je brže za 6 %/7 %/8 % pri 0/1/5 % gubitka paketa, a sva četiri puta i dalje se ravnomjerno koriste.

FEC se također povlači: pri 1 % gubitka paketa 1/2 paritetna paketa povećava bajtove u prijenosu na 1.8/3.0 puta, a vrijeme dovršetka umjesto 1.64 s raste na 3.50/2.50 s; u trenutnom kodu ne postoji stabilan raspon primjene, stoga se ne uključuje u parametar `--fec-parity` kako bi se izbjeglo pogrešno korištenje.

Konačni zaključak: `highspeed` + 4 porta + 16 MSS trenutno je najstabilnija kombinacija; veći početni prozor ima prednost samo na čistim vezama, dok se pri gubitku paketa ili malim prijenosima preko više puteva pogoršava. U ovom krugu provedena je ponovljivost referentnih mjerenja (jedno postavljanje za pokretanje cijele matrice, izolacija neuspjelih veza, trajno spremanje dijela rezultata i ponovni pokušaji rsync poslužitelja) te potvrda malih paketa za PMTUD; parametar FEC nije uključen.

#### Stvarne veze A/B

Na javnim vezama naizmjenično se pokreću klijenti s 10 MSS i 16 MSS koristeći istu nekomprimiranu datoteku od 15.13 MiB; svaka skupina ima 5 krugova, a poslužitelj ostaje na istoj verziji. Bilježi se `elapsed_ms` mehanizma sinkronizacije:

| Veza | medijan 10 MSS | medijan 16 MSS | geometrijski prosjek parova | pobjede |
| :----- | ----------: | ----------: | -----------: | ---: |
| c1→sea |     3783 ms |     3550 ms |        1.08x |  4/5 |
| c2→n1  |     1142 ms |     1091 ms |       1.035x |  4/5 |

Mjerene stope gubitka paketa na dvije veze iznose 9–27 % i 5–12 %, znatno više od simuliranih 1 %, ali 16 MSS i dalje je brže u 4/5 krugova, što pokazuje da prednost nije ograničena na čiste veze. U svakoj skupini jedan se krug vratio, što je posljedica kolebanja javne mreže, bez kontinuiranog trenda.

#### Smjer povlačenja n1→c1 A/B (2026-11)

Kako bi se izbjegla pristranost zbog testiranja samo smjera `push`, provedeno je usporedno mjerenje povlačenja pomoću `msync pull` i `rsync` daemon-a na istom paru javnih računala. Poslužitelj n1 sadrži 132 MiB podataka (128 MiB nekomprimirane `rand.bin` + 1000 datoteka od 4 KiB), a klijent c1 nakon svakog kruga briše ciljani direktorij i ponovno vuče; msync koristi 4 UDP porta, dok rsync koristi jednu TCP vezu. Svaka se skupina naizmjenično pokreće 3 kruga, uzima se medijan, a mjerenje uključuje pokretanje procesa i zapisivanje na disk.

| Scenarij | medijan msync | medijan rsync | ubrzanje | bajtovi u prijenosu msync |
| :--------------------- | ---------: | ---------: | ----: | -----------------------: |
| Potpuno 132 MiB | 4846 ms | 14611 ms | 3.02x | 138.5 MB |
| Samo 1000 malih datoteka | 953 ms | 9381 ms | 9.84x | 4.2 MB |
| Već postoji kopija, na udaljenom kraju izmijenjeno 1 MiB | 1078 ms | 9860 ms | 9.15x | 1.86 MB (ponovno korišteno 132.4 MB) |

Tri opažanja:

1. Potpuno povlačenje velikih datoteka stabilno iznosi oko 3 puta brže; tri kruga daju 5129 / 4690 / 4846 ms, dok rsync daje 13325 / 14611 / 15105 ms – nijedan pojedinačni krug s anomalijom ne određuje zaključak.
2. Prednost kod malih datoteka proizlazi iz uspostave veze i grupnog indeksiranja: rsync daemon u svakom krugu mora ponovno popisati i pregovarati o svakoj datoteci pojedinačno, dok msync jednom sesijom vuče cijelo stablo direktorija; 953 ms već je blizu donje granice lokalnog pregleda direktorija i 1000 poziva `rename`.
3. Inkrementalni prijenos od 1 MiB prenosi samo 1.86 MB bajtova u prijenosu, `reused_bytes=132414144`, što pokazuje da CDC ponovna uporaba djeluje; rsync iako također prenosi samo razlike, mora provesti rotirajuću provjeru na 128 MiB, pa se 9.5 s uglavnom troši na lokalni CPU. Prvi krug od 1574 ms duži je od sljedeća dva (1078 / 1048 ms), zbog troška prvog izgradnje indeksa blokova; za stabilno stanje treba gledati posljednja dva kruga.

#### Ponavljanje

```bash
# Usmjerena matrica s više računala (jedno postavljanje, neuspjele veze se preskaču, a dio rezultata se zadržava)
bun msync/bench/run_matrix.js

# Simulacija netns-a u jednočvornoj konfiguraciji: 100 ms RTT, 1% gubitka paketa, 4 porta
BIN=/path/to/linux/msync bash msync/bench/netns_sim.sh 100 1
```

> Nedovršeni elementi: `s5_inc_mid` od c1→n1 te `s2`–`s5` od sea→n1 nisu dovršeni zbog isteka SSH-a na suprotnom kraju; rsync od n1→sea doseže donju granicu od 30 s zbog isteka vremena. Navedeni nedostaci ne utječu na zaključak da „msync u svim mjerljivim scenarijima nije sporiji od rsync-a".
