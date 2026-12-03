Testausaika: 2026-12-01; Apple M2 Max (12 ydintä, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Datatason viivästys

Taulukon yksikkö: `ns`, pienempi on parempi; 1 k:n paketin loopback lasketaan paketikohtaisena keskiarvona.

| Testi                                                            |   Keskiarvo |
| ------------------------ | ----------: |
| Datakehyksen otsakkeen koodaus/dekoodaus                         |        60.8 |
| ACK-kehyksen koodaus/dekoodaus                                   |       104.0 |
| 1 k:n paketin loopbackin lähetys ja vastaanotto (pakettia kohti) |     1,067.6 |
| 1 MiB:n nelireitillinen sekasortainen uudelleenjärjestely        |   139,725.3 |
| 4 reitillä 5 %:n paketinkatolla SACK-palautus                    | 1,610,945.6 |

### Datatason läpimeno

Taulukon yksikkö: `GiB/s`, suurempi on parempi.

| Testi                                                     | Läpimeno |
| ------------------------ | ----: |
| Datakehyksen otsakkeen koodaus/dekoodaus                  |    19.93 |
| 1 MiB:n nelireitillinen sekasortainen uudelleenjärjestely |     6.99 |
| 4 reitillä 5 %:n paketinkatolla SACK-palautus             |     0.75 |

1 k:n paketin loopbackin läpimeno on 0.94 Mpps.

### Testausmenetelmä

Jokainen testi lämmitetään itsenäisesti 3 sekunnin ajan, minkä jälkeen kerätään 100 näytettä ja lasketaan keskiarvo. Keheyn otsakkeen ja ACK:n koodauksessa/dekoodauksessa käytetään 1300 tavun kuormaa; nelireitin palautuksessa on kiinteä 5 %:n paketinkato ja 1.3 Mt:n kokonaismäärä; sekasortaisessa uudelleenjärjestelyssä käytetään 1 MiB:n viestiä, jossa jokainen lohko saapuu sekajärjestyksessä.

### Toistettavuus

```sh
cargo bench -p mpath-core --bench core_hotpath
```
