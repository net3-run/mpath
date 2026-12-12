Przez 7 rzeczywistych połączeń publicznych (agregacja 4 portów UDP, w porównaniu z `rsync`; połączenia z przekroczonym czasem oczekiwania uwzględniono w dolnej granicy przekroczenia, obliczając geometryczną średnią w tych samych warunkach `≥`):

![Porównanie wydajności transmisji publicznej msync na wielu hostach](https://radicle.network/nodes/oak.radicle.garden/rad:zgk44J9zU8pRPnDKp728odrhXCbC/raw/msync/bench/chart.svg)

| Scenariusz testowy                 | msync (s) |   rsync -a (s) | rsync -az (s) | Przyspieszenie względem -a | Przyspieszenie względem -az |
| :----------------------- | --------: | -------------: | ------------: | -----------: | ------------: |
| Niekompresowalny pojedynczy plik `.tar.xz` |      3.24 | ≥10.83 (1 przekroczenie) |             - |       ≥3.34x |             - |
| Kompresowalny pojedynczy plik `.tar`      |      2.62 |  ≥8.67 (1 przekroczenie) | ≥6.09 (1 przekroczenie) |       ≥3.31x |        ≥2.33x |
| 2290 małych plików po rozpakowaniu        |      2.51 | ≥10.68 (2 przekroczenia) | ≥6.49 (1 przekroczenie) |       ≥4.26x |        ≥2.59x |
| Przyrost na końcu +64 KiB         |      1.74 |           4.52 |          4.16 |        2.60x |         2.39x |
| Przyrost w środku +64 KiB         |      1.42 |           4.08 |          3.74 |        2.88x |         2.64x |
