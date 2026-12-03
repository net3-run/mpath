Vertinimo laikas: 2026-12-01; Apple M2 Max (12 branduolių, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Duomenų plokštumos delsa

Lentelėje naudojamas vienetas `ns`; kuo mažesnė reikšmė, tuo geriau. 1k paketų grįžtamojo ryšio testo laikas apskaičiuotas vienam paketui.

| Bandomasis testas                                                       |    Vidurkis |
| ------------------------ | ----------: |
| Duomenų kadro antraštės kodavimas ir dekodavimas                        |        60.8 |
| ACK kadro kodavimas ir dekodavimas                                      |       104.0 |
| 1k paketų grįžtamojo ryšio siuntimas ir gavimas (vienam paketui)        |     1,067.6 |
| 1 MiB pranešimo, gauto netvarkinga tvarka keturiais keliais, surinkimas |   139,725.3 |
| SACK atkūrimas 4 keliais esant 5 % paketų praradimui                    | 1,610,945.6 |

### Duomenų plokštumos pralaidumas

Lentelėje naudojamas vienetas `GiB/s`; kuo didesnė reikšmė, tuo geriau.

| Bandomasis testas                                                       | Pralaidumas |
| ------------------------ | ----: |
| Duomenų kadro antraštės kodavimas ir dekodavimas                        |       19.93 |
| 1 MiB pranešimo, gauto netvarkinga tvarka keturiais keliais, surinkimas |        6.99 |
| SACK atkūrimas 4 keliais esant 5 % paketų praradimui                    |        0.75 |

1k paketų grįžtamojo ryšio pralaidumas – 0.94 Mpps.

### Vertinimo metodika

Kiekvienas bandomasis testas atskirai 3 sekundes įšildomas, po to renkama 100 mėginių ir apskaičiuojamas jų vidurkis. Kadro antraštės ir ACK kodavimui bei dekodavimui naudojama 1300 baitų naudingoji apkrova; keturių kelių atkūrimo teste fiksuojamas 5 % paketų praradimas ir 1.3 MB bendras duomenų kiekis; netvarkingos sekos surinkimui naudojami 1 MiB pranešimai, kurių kiekvienas blokas atvyksta ne eilės tvarka.

### Rezultatų atkartojimas

```sh
cargo bench -p mpath-core --bench core_hotpath
```
