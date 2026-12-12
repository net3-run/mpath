### Julkisen verkon suunnalliset linkit

Suunnallisten linkkien pariparitesti suoraan yhdistettävien julkisen verkon isäntien välillä: jokainen linkki otetaan käyttöön erikseen, minkä jälkeen ajetaan peräkkäin enintään 5 skenaariota, jotta vältetään välimuistivaikutelma, jossa "sama kone toimii sekä asiakkaana että palvelimena". Linkkejä on yhteensä 11 ja päteviä skenaarioita 48; loput yhdistelmät jätettiin pois palomuurin

Testausasetelma: 4 portin UDP-aggregointi, `highspeed`-ruuhkansäätö, `--no-gitignore`; vastapää on `msync serve --once`, asiakas on `msync push`. `rsync` käyttää asetusta `-a` ja samaa käyttöönotettua korpustietopuuta kuin `msync`. Yhden siirron aikakatkaisuraja on 30 s; aikakatkaisu merkitään "aikakatkaisuvoitoksi", eikä arvoja väärennetä.

#### Yhteyksien yleiskatsaus

| Yhteys      | Kohtauksia | msync yhteensä | rsync yhteensä | Kokonaisnopeutus | Kohtauskohtainen geometrinen keskiarvo |
| :-------- | -----: | ---------: | ---------: | -------: | -------------: |
| c1→sea    |      5 |     30.09s |     95.78s |    3.18x |          3.14x |
| c2→n1     |      5 |     21.87s |     79.64s |    3.64x |          3.70x |
| c3→sea    |      5 |     30.18s |     82.54s |    2.74x |          2.69x |
| local→sea |      5 |      2.94s |      6.72s |    2.28x |          2.13x |
| s1→n1     |      5 |     19.27s |     40.81s |    2.12x |          2.10x |
| c2→sea    |      5 |     33.39s |     95.28s |    2.85x |          2.84x |
| s1→sea    |      5 |     40.37s |     89.59s |    2.22x |          2.18x |
| c1→n1     |      4 |     16.89s |     33.97s |    2.01x |          2.00x |
| n1→sea    |      3 |     41.64s |       Aikakatkaisu | Aikakatkaisuvoitto |              - |
| c3→n1     |      5 |     20.86s |     80.35s |    3.85x |          3.88x |
| sea→n1    |      1 |      6.87s |      7.94s |    1.16x |          1.16x |

#### Nopeutussuhteet kohtauskohtaisesti

`s1_xz`：noin 16 MiB paineistamaton `.tar.xz`; `s2_tar`：noin 18 MiB paineistettava `.tar`; `s3_small`：noin 2 000 pientä tiedostoa; `s4_inc_tail` / `s5_inc_mid`：lisää 64 KiB:n loppu- / keskiosaan olemassa olevaan kopioon.

| Linkki        | s1_xz | s2_tar | s3_small | s4_inc_tail | s5_inc_mid |
| :-------- | ----: | -----: | -------: | ----------: | ---------: |
| c1→sea    | 3.53x |  3.50x |    3.53x |       2.53x |      2.76x |
| c2→n1     | 4.37x |  2.76x |    2.97x |       4.22x |      4.60x |
| c3→sea    | 2.39x |  3.89x |    2.60x |       2.14x |      2.73x |
| local→sea | 1.33x |  6.81x |    3.02x |       1.45x |      1.10x |
| s1→n1     | 2.25x |  2.86x |    1.45x |       2.24x |      1.97x |
| c2→sea    | 3.68x |  2.51x |    2.40x |       3.09x |      2.67x |
| s1→sea    | 3.08x |  2.13x |    1.96x |       2.34x |      1.63x |
| c1→n1     | 1.82x |  2.03x |    2.21x |       1.98x |          — |
| n1→sea    |  aikakäs |   aikakäs |     aikakäs |           — |          — |
| c3→n1     | 4.17x |  4.12x |    3.06x |       3.56x |      4.69x |
| sea→n1    | 1.16x |      — |        — |           — |          — |

#### Mitä tiedot kertovat

1. Suuren RTT:n ja pakettihävikin linkit ovat keskeisin haaste. c1→sea-, c2→n1- ja c3→n1 -tyyppiset mantereiden väliset linkit pysyvät vakaasti 2.5–4.7-kertaisina; n1→sea-suunnassa rsync ylittää aikakäsen kaikissa kolmessa tapauksessa 30 sekunnissa, mutta msync ehtii yhä 13–15 sekunnissa, mikä osoittaa, että yksittäinen TCP-yhteys pettää jo korkean BDP:n ja satunnaisen pakettihävikin kohdalla, kun taas useiden porttien UDP-aggregaatio + BBR-tyylinen kaistanleveyden tunnistus pystyvät edistämään siirtoa.
2. Lyhyen RTT:n yhteyksissä hyöty pienenee. local→sea:n kanta- ja keski-indeksen lisäys on vain 1.10–1.45-kertainen, ja sea→n1:n puristamattomassa yksittäisessä tiedostossa 1.16-kertainen. Kun RTT on matala, rsync:n putkistus ei ole vielä RTT:n pullonkaulassa, ja msync:n käsittely, yhteyden muodostus sekä lohkoittainen vahvistus muodostavat kiinteän kustannuksen. Kyse ei ole läpäisykyvyn pullonkaulasta vaan pienten tehtävien kustannusten jakautumisongelmasta.
3. Pikatiedostotapaukset riippuu hakemistoindeksistä, ei linjanopeudesta. s3_small antoi 9 mitattavalla kanavalla suhteen 1.45–3.53, mikä on pienempi kuin useimilla samojen kanavien suurten tiedostojen osalta; 2 000 tiedoston paloitus, tiivisteen lasku ja tiedostokohtainen kirjoitus vievät merkittävän osuuden. Jatkuvassa optimoinnissa kannattaa priorisoida indeksin/kirjoituksen putki eikä porttien lisäämistä.
4. Inkrementaaliset tapaukset ovat edelleen sidottuja ”tiivisteiden vertailu ensin”-rajoitukseen. Kun lisätään vain 64 KiB, msync käy silti läpi koko indekkipuun; 3–7 sekunnin suurten tiedostojen siirroissa amortisoituna tulos on edelleen 1.6–3.1-kertainen, mutta absoluuttinen aika johtuu indeksin läpikäynnistä.

#### Pullotukot ja simulaatiot

Yhden koneen kahden verkkonimiakkeuden välille `tc netem`-työkalulla injektoidaan 100 ms:n RTT ja satunnaista pakettihäviötä (1 % suuntaa kohti); julkisen verkkomelun eristämisen jälkeen pullotukka toistetaan:

| Koe | Tulos | Johtopäätös |
| :------------------------------------------- | :------------------------------------------------------- | :------------------------------------ |
| 0 % pakettihäviö, 10 / 16 MSS | 1.55 s / 1.46 s | 16 MSS nopeampi 6 %, silti 1.58-kertainen rsync:ää vasten |
| 0 % pakettihäviö, 20 / 32 MSS | 1.41 s / 1.34 s | Puhdas kanava nopeampi, mutta ks. kaksi seuraavaa riviä |
| 32 MSS + reitin musta aukko | PMTUD:n takautuminen 0.26 s → n. 3 s | Pienien paketkien vahvistuspingien lisääminen palautti 0.26 s:iin |
| >24 MSS + 128 KiB monipolkuinen | hion nelipolun testi epäonnistui | Pienet siirrot jamaavat yhdellä polulla, yli 24 MSS:ää ei käytetä |
| 1 % pakettihäviö, 10 / 16 / 20 MSS | 1.64 / 1.53 / 1.50 s | 16 MSS nopeampi 7 % |
| 5 % pakettihäviö, 10 / 16 / 20 MSS | 1.82 / 1.68 / 1.97 s | 20 MSS:llä ilmenee pakettihäviöiden purkauksia, 16 MSS vakain |
| 0 % pakettihäviö, rsync samalla kanavalla | 2.31 s | 16 MSS nopeampi 1.58-kertainen |
| 1 % paketinmenetys, rsync samalla linkillä    | 2,78 s                                                   | 16 MSS 1,82-kertain nopeampi          |
| 1 % paketinmenetys, `highspeed` / `balanced` / `smooth` | 80 / 4,9 / 3,65 Mbps                                     | Paketinmenetyksellä vain `highspeed` toimii |
| 5 % paketinmenetys, 1 / 2 / 4 porttia        | 30 / 59 / 70 Mbps (4,26 / 2,14 / 1,82 s)                | 4 porttia paras; 1 portti hitaampi kuin rsync 3,64 s |
| 1 % paketinmenetys, 4 / 8 porttia            | 1,55 s / 1,62 s                                          | Ei lisähyötyä 8 portilla, pidetään 4 porttia |
| 1 % paketinmenetys, FEC 0 / 1 / 2 pariteettipakettia | 1,64 s / 3,50 s / 2,50 s; verkkotavut 16,7 / 30,5 / 49,7 MB | FEC:llä ei vakaata hyötyä; ikkuna ja ylimääräisyys hidastavat |

Tämän perusteella toteutettiin kaksi siihen liittyvää muutosta:

- `PmtudState` lähettää proaktiivisesti MTU:ta pienen ping-paketin, kun kolme isoa pakettia menetetään peräkkäin eikä lähiaikana ole pienien pakettien ACK-vastausta. Pongin vastaanottua reitti merkitään "pienet paketit toimivat" -tilaan, jolloin mustan reikänopea palautus ei enää riipu sovelluskerroksen pienpakettiliikenteestä. Ennen korjausta 32 MSS hidasti `mixed_traffic_blackhole` -palautuksen 0,26 s:sta noin 3 s:aan; korjauksen jälkeen aika palasi 0,26 s:aan, eikä `general_loss` enää virheidentifioi.
- `msync`n synkronisointisessio käyttää 16 MSS:ää, ja `mpath-core`-kirjaston oletus pysyy IW10:ssa, ettei se vaikuta ei-synkronoivia kutsujiisiä. 20 MSS on 0 % paketinmenetyksellä nopeampi (1,41 s), mutta 5 % paketinmenetyksellä hidastuu 1,97 s:iin; 24 MSS tai enemmän tiivistää 128 KiB siirron yhdelle reitille. 16 MSS on 0/1/5 % paketinmenetyksellä 6/7/8 % nopeampi, ja neljää reittiä käytetään tasaisesti.

FEC:llä on vastaava taantumus: 1 % paketinmenetyksellä 1–2 pariteettipakettia kasvattaa verkkotavut 1,8–3,0-kertaiseksi, ja kokonaishyötyaika pitenee 1,64 s:sta 3,50/2,50 s:aan. Nykyisessä koodissa FEC:llä ei ole vakaata soveltuvuuden väliä, joten `--fec-parity`-parametria ei sisällytetä virheellisen käytön välttämiseksi.

Lopullinen johtopäätös: `highspeed` + 4 porttia + 16 MSS on tällä hetkellä vakain yhdistelmä; suurempi alkuihkunakoko on edullinen vain puhtaalla linkillä, mutta paketinmenetyksessä tai monireittisessä pienessä siirrossa suorituskyky heikkenee. Tässä kierroksessa toteutettiin testien toistettavuus (ysi deployointi koko matriisille, linkkikohtainen virheiden eristely, osittaisresultaatusten säilyttäminen, rsync-daemonin uudelleenyritys) sekä PMTUD:n pienpaketin varmistus; FEC-parametria ei sisällytetä.

#### Todelliset linkit A/B

Julkisilla verkkoreiteillä sama 15,13 MiB tiivistämätön tiedosto ajettiin vuorotellen 10 MSS:n ja 16 MSS:n asiakkailla, 5 kierrosta per ryhmä, palvelimen versio pysyi samana, synkronisointimoottorin `elapsed_ms`:

| Linkki | 10 MSS mediana | 16 MSS mediana | Parittain geometrinen keskiarvo | Voitot |
| :----- | ----------: | ----------: | -----------: | ---: |
| c1→sea |     3783 ms |     3550 ms |        1.08x |  4/5 |
| c2→n1  |     1142 ms |     1091 ms |       1.035x |  4/5 |

Kahden linkin mitatut paketinmenetysasteet olivat 9–27 % ja 5–12 %, huomattavasti simulaation 1 %:a korkeammat, mutta 16 MSS oli silti 4/5 kierrosta nopeampi, mikä osoittaa ettei hyöty ole puhtaiden linkkien yksinoikeus. Jokaisessa ryhmässä oli yksi kierros, jossa suorituskyky heikkeni, mikä johtuu julkisen verkon volatiliteetista eikä muodosta jatkuvaa trendiä.

#### n1→c1 pull-suunta A/B (2026-11)

Välttääksesi, että vain `push`-suuntaa mitataan ja syntyy suuntasuuntautuneisuutta, `msync pull` ja `rsync`-daemon ajoitettiin samalle julkiselle parille vetovertailua varten. Palvelin n1 pitää 132 MiB ainekokoelman (128 MiB tiivistämätön `rand.bin` + 1000 kpl 4 KiB pieniä tiedostoja), ja asiakas c1 tyhjentää kohdekansion ja vetoaa uudelleen jokaisella kierroksella; msync käyttää 4 UDP-porttia, rsync yhtä TCP-yhteyttä. Jokainen ryhmä ajetaan vuorotellen 3 kierrosta, otetaan mediaani, ja aikamittaaminen sisältää prosessin käynnistyksen ja kirjoittamisen levylle.

| Skenaario              | msync mediana | rsync mediana |  Nopeutus |           msync verkkotavut |
| :--------------------- | ---------: | ---------: | ----: | -----------------------: |
| Täysi siirto 132 MiB   |    4846 ms |   14611 ms | 3,02x |                 138,5 MB |
| Vain 1000 pientä tiedostoa |     953 ms |    9381 ms | 9,84x |                   4,2 MB |
| Kopya jo olemassa, etämuutos 1 MiB |    1078 ms |    9860 ms | 9,15x | 1,86 MB (palautettu 132,4 MB) |

Kolme havaintoa:

1. Isojen tiedostojen täysi veto pysyy vakaasti noin 3-kertaisena, kolme kierrosta oli 5129 / 4690 / 4846 ms, rsync 13325 / 14611 / 15105 ms, eikä yksittäinen poikkeuksellinen kierros hallitse johtopäätöstä.
2. Pienten tiedostojen etu johtuu yhteyden muodostuksesta ja joukko-indeksoinnista: rsync-daemon joutuu jokaisella kierroksella uudelleen listamaan ja neuvottelemaan tiedostokohtaisesti, kun taas msync käyttää yhtä istuntoa koko hakemiston vedoon, ja 953 ms on jo lähellä paikallisen hakemiston läpikäynnin ja 1000 `rename`-operaation alarajaa.
3. 1 MiB:n incrementaali siirsi vain 1,86 MB verkkotavuja, `reused_bytes=132414144`, mikä osoittaa CDC-palautuksen toimivan; rsync siirtää tosin vain erosiavien lohkoja, mutta joutuu silti tekemään liukuvan tarkistuksen 128 MiB:lle, ja 9,5 s kului pääosin paikalliselle CPU:lle. Ensimmäisen kierroksen 1574 ms on korkeampi kuin seuraavien kahden 1078 / 1048 ms, mikä johtuu lohko-indeksin ensimmäisestä rakentamisesta; vakaassa tilassa tulisi katsoa kaksi viimeistä kierrosta.

#### Toisto

```bash
# Moniajoytteinen suunnattu matriisi (ysi deployointi, virheelliset linkit ohitetaan ja osittaiset tulokset säilytetään)
bun msync/bench/run_matrix.js

# Yksisolmuisen netns-simulointi: 100 ms:n RTT, 1 %:n pakettihävikki, 4 porttia
BIN=/path/to/linux/msync bash msync/bench/netns_sim.sh 100 1
```

> Suorittamatta jääneet kohdat: c1→n1:n `s5_inc_mid` sekä sea→n1:n `s2`–`s5` eivät suoritune loppuun vastapuolen SSH-aikakatkaisun vuoksi; n1→sea:n rsync: 30 s on aikakatkaisun alaraja. Nämä puutteet eivät vaikuta päätelmään, jonka mukaan "msync ei ole missään mitattavissa olevassa skenaariossa hitaampi kuin rsync".
