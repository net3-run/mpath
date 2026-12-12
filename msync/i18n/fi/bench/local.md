### Paikallinen loopback

Loopback-linkissä ei ole verkkoviivettä eikä pakettihävikkiä, joten sitä käytetään protokollan, hashtauksen ja levykuormituksen tarkasteluun. Testikoneena käytettiin Apple M2 Maxia (12-ydintä, 64 GiB) macOS 27.0.1 -käyttöjärjestelmällä; `msync` ajettiin loopbackissa neljän UDP-portin kautta komentoilla `serve` ja `sync`, ja `rsync 3.5.2` suoritti paikallisen hakemiston kopioinnin. Jokainen ryhmä ajettiin vuorotellen viisi kertaa, ja tulokseksi otettiin mediaaniarvo. Siirtojen ennen ja jälkeen tarkistettiin täydellinen SHA-256-tarkistussumma, ja vianmäärityspäivitykset poistettiin käytöstä.

`rsync`-inkrementaalissa siirrossa käytettiin kohtia `--no-whole-file --modify-window=-1`, jotta oletusarvoisen sekuntitason muokkausajan vuoksi alle sekunnin muutoksia ei jätettäisi havaitsematta; `rsync` käytti kohtaa `--delete`, ja `msync` kohtia `--no-gitignore` ja `rsync`-ohjelman mukaisen täydellisen hakemistotason varmistamiseksi.

Täydellinen synkronointi:

| Tilanne | Tiedostojen määrä | Tietomäärä | msync | rsync -a | Aikasuhde |
| :------------- | -----: | -------: | ------: | -------: | -----: |
| Yhden tiedoston sekalainen kuormitus | 1002 | 1153 MiB | 1227 ms | 1645 ms | 1.34x |
| Pienet tiedostot | 5000 | 9.6 MiB | 788 ms | 808 ms | 1.03x |
| Lähdekoodirepositorio | 3009 | 62.5 MiB | 632 ms | 683 ms | 1.08x |
| crate-lähde | 8227 | 425 MiB | 2682 ms | 2383 ms | 0.89x |

Huippumuisti:

| Tilanne | msync | rsync |
| :------------- | ------: | ------: |
| Yhden tiedoston sekalainen kuormitus | 568 MiB | 9.2 MiB |
| Pienet tiedostot | 26 MiB | 9.3 MiB |
| Lähdekoodirepositorio | 74 MiB | 10 MiB |
| crate-lähde | 85 MiB | 23 MiB |

Inkrementaalisessa synkronoinnissa muutettiin suurimman tiedoston 4 KiB:ta; yhden tiedoston tilanteessa muutettiin lisäksi 1 MiB:ta:

| Tilanne | Muutoksen määrä | msync | rsync -a | Aikasuhde |
| :------------- | ------------: | ------: | -------: | -----: |
| Yhden tiedoston sekalainen kuormitus | 1 MiB + 4 KiB | 1131 ms | 927 ms | 0.82x |
| Lähdekoodirepositorio | 4 KiB | 78 ms | 129 ms | 1.65x |
| crate-lähde | 4 KiB | 72 ms | 199 ms | 2.76x |

Yhden tiedoston täydellisessä siirrossa `msync` siirsi vakio-olosuhteissa noin 539 MiB:tä, kun `rsync` siirsi alkuperäiset 1153 MiB:tä; pakattavissa oleva teksti pieneni huomattavasti zstd-kompression jälkeen, kun taas pakkaamattomat satunnaiset osiot säilyivät lähes alkuperäisessä koossaan. Inkrementaalisessa siirrossa `msync` lähetti vain 24–62 KiB:n lohkojen tiivistelmät ja muutetut lohkot; loput lohkot käytettiin uudelleen paikallisista vanhoista tiedostoista.

Loopback-linkin kaista on riittävä ja viive lähes nolla, joten `rsync`-ohjelman paikallinen inkrementaalinen uudelleenrakentaminen on jo tarpeeksi nopeaa; siksi yhden tiedoston inkrementaalinen siirto on `msync`-ohjelmalla hitaampi kuin `rsync`-ohjelmalla. Julkisella verkkolinkillä inkrementaalisen siirron pullonkaula on meno-paluun viive eikä paikallinen levy. Tällöin `msync`-ohjelman lohkoittainen siirto ja paikallinen kierrätys ovat edullisempia; ks. edellisessä osiossa esitetyt todelliset julkisen verkon tiedot.

`msync`-ohjelman huippumuistinkäyttö on suurempi kuin `rsync`-ohjelman; se johtuu pääasiassa `hio`-moduulin vastaanottosivupoolista ja `mpath`-moduulin keskenmenossa olevien tietojen ikkunasta. Nykyisin muisti varataan huippuarvon mukaan, mutta myöhemmin sitä voidaan supistaa polun MTU:n ja keskenmenossa olevien bittien perusteella.

Toistettavuus:

```sh
./msync/bench/rsync_bench.py --runs 5 \
  --corpus repo=/var/tmp/msync-real/repo \
  --corpus crates=/var/tmp/msync-real/registry
```
