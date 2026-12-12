### Vietinis galas į galą palyginimas

Vertinimo aplinka: Apple M2 Max (12 branduolių, 64 GiB), macOS aarch64; parity `0x325c8c49406cb3d4`.

#### Srauto pralaidumas

Lentelėje nurodytas vienetas – `MiB/s`, didesnė reikšmė yra geresnė. Santykinis daugiklis apskaičiuojamas dabartinę implementaciją padalijant iš atitinkamos bazinės implementacijos:

| Implementacija  | stream | santykinis mpath | santykinis tcp | santykinis quinn |
| ----- | -----: | ---------: | -------: | ---------: |
| mpath |  278.4 |       1.00 |     0.07 |       1.68 |
| tcp   | 3846.4 |      13.82 |     1.00 |      23.23 |
| quinn |  165.6 |       0.59 |     0.04 |       1.00 |

#### Dvigubo kelio uždelsimas

Lentelėje nurodytas vienetas – `µs`, mažesnė reikšmė yra geresnė:

| Implementacija  | P50 | P95 | santykinis mpath P50 | santykinis mpath P95 |
| ----- | --: | --: | -------------: | -------------: |
| mpath |  29 |  41 |           1.00 |           1.00 |
| tcp   |  20 |  29 |           0.69 |           0.71 |
| quinn |  40 |  54 |           1.38 |           1.32 |

Atkūrimo komandos:

```sh
cargo bench -p mpath-hio --bench hio_compare -- --json
```

Šaltinio duomenys: [mpath-hio/bench/data/local.json](https://atomgit.com/net3/mpath/tree/main/mpath-hio/bench/data/local.json).

### Vidinis karštasis kelias

Vertinimo laikas: 2026-12-01; Apple M2 Max (12 branduolių, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

#### Nulinis kopijavimas ir puslapių baseinas

Lentelėje delsos vienetas – `ns`, o pralaidumo vienetas – `GiB/s`.

| Kelias                    |   Delsa |  Pralaidumas |
| ----------------------- | -----: | ----: |
| GRO bendras nulinis kopijavimas, 44 segmentai    |  187.2 | 302.0 |
| GRO kopijavimas, 44 segmentai          | 1590.4 |  35.6 |
| Puslapių baseino seal/open, 1380 B   |  183.6 |   7.0 |
| Krūvos kopijavimas, seal/open, 1380 B |  179.3 |   7.2 |

GRO pralaidumas apskaičiuojamas pagal supjaustytų arba nukopijuotų baitų skaičių, neįskaitant vėlesnio protokolo apdorojimo; tiek puslapių baseino, tiek krūvos keliai apima vieną visą seal/open operaciją.

#### Laikmačio ratas

Lentelėje bendros trukmės vienetas – `ns`, o kiekvienos sesijos trukmė apskaičiuojama bendrą trukmę padalijus iš sesijų skaičiaus.

| Sesijų skaičius |    Bendra trukmė | Kiekvienai sesijai |
| ------ | --------: | -----: |
| 1      |      40.6 |   40.6 |
| 64     |     831.8 |   13.0 |
| 1024   |  12,930.3 |   12.6 |
| 10000  | 115,319.5 |   11.5 |

#### UDP ir TCP

Lentelėje delsos vienetas – `µs`, o pralaidumo vienetas – `MiB/s`.

| Bazinis testas                 |  Delsa |  Pralaidumas |
| -------------------- | ----: | ----: |
| UDP 64×1380 masinis siuntimas ir priėmimas | 352.0 | 239.3 |
| TCP kilpos dvigubas kelias, 1380 B  |  37.2 |  70.8 |

#### Vertinimo metodas

GRO bendrojo kelio atveju supjaustomas tik 44 segmentų perteklinis paketas, o kopijavimo kelyje nukopijuojamas toks pats baitų skaičius; tiek puslapių baseino, tiek krūvos keliai atlieka vieną 1380 baitų seal/open operaciją. UDP baziniame teste kiekviename cikle siunčiami 64 po 1380 baitų duomenų paketai ir visi priimami; TCP baziniame teste kilpiniame ryšyje atliekamas vienas dvigubas kelias; laikmačio rate, esant 1, 64, 1024 ir 10000 sesijų, po vieną kartą atliekama upsert operacija ir nusegimų nuskaitymas.

#### Atkūrimas

```sh
cargo bench -p mpath-hio --bench hio_hotpath
```
