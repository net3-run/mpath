Per 7 realių viešųjų tinklo kanalų (4 kanalų UDP agregavimas, palyginimas su `rsync`; peržengimo kanalai pagal apatinę peržengimo ribą įtraukiami į tą pačios metodikos geometrinį vidurkį `≥`):

![msync – daugelio kompiuterių viešojo tinklo perdavimo našumo palyginimas](https://radicle.network/nodes/oak.radicle.garden/rad:zgk44J9zU8pRPnDKp728odrhXCbC/raw/msync/bench/chart.svg)

| Testavimo scenarijus                 | msync (s) |   rsync -a (s) | rsync -az (s) | Pagreitis vs -a | Pagreitis vs -az |
| :----------------------- | --------: | -------------: | ------------: | -----------: | ------------: |
| Nesuglaudžiamas vienas failas `.tar.xz` |      3.24 | ≥10.83 (1 peržengimas) |             - |       ≥3.34x |             - |
| Suglaudžiamas vienas failas `.tar`      |      2.62 |  ≥8.67 (1 peržengimas) | ≥6.09 (1 peržengimas) |       ≥3.31x |        ≥2.33x |
| 2290 išpakuotų mažų failų        |      2.51 | ≥10.68 (2 peržengimai) | ≥6.49 (1 peržengimas) |       ≥4.26x |        ≥2.59x |
| Pabaigos inkrementas +64 KiB         |      1.74 |           4.52 |          4.16 |        2.60x |         2.39x |
| Vidurio inkrementas +64 KiB         |      1.42 |           4.08 |          3.74 |        2.88x |         2.64x |
