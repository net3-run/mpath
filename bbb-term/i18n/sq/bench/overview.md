Mikro-benchmark Criterion në një kompjuter të vetëm (Apple M2 Max (12 bërthama, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Kapaciteti i analizimit VT për ekran 200×60:

![Kapaciteti i analizimit të terminalit bbb-term për ngarkesa të ndryshme](https://x-0.kdns.fr/ERAnyL_rOVkRnOrk8yg-M2f461V94WPcdIP_6dHB46g)

Njësia në tabelë është `MiB/s`; sa më e madhe, aq më mirë:

| Ngarkesa             | Kapaciteti |
| --------------- | -----: |
| SGR i përsëritur     |     1039.1 |
| ASCII i pastër       |      700.3 |
| ANSI/UTF-8 i përzier |      673.0 |
| Rrotullim i ekranit  |      507.5 |
| CJK i pastër         |      315.8 |
| CJK i përzier        |      206.3 |

Kodimi i diferencës 19.7 µs, dekodimi i diferencës 30.4 µs, renderimi ANSI 27.5 µs, parashikimi i shtypjes së tasteve 44.2 ns.
