Thar 7 bhuidhnean de cheanglaichean poblach fìor (cruinneachadh UDP 4-phòrt, an coimeas ri `rsync`; thèid ceanglaichean a bha air ùine-thairis a chunntadh a' cleachdadh crìoch ìosal an ùine-thairis anns a' chuibheasachd gheoimeatrach den aon bhunait `≥`):

![Coimeas coileanaidh sgaoilidh poblach ioma-chunntair airson msync](https://radicle.network/nodes/oak.radicle.garden/rad:zgk44J9zU8pRPnDKp728odrhXCbC/raw/msync/bench/chart.svg)

| Suidheachadh deuchaind               | msync (s) |   rsync -a (s) | rsync -az (s) | Luathadh an coimeas ri -a | Luathadh an coimeas ri -az |
| :----------------------- | --------: | -------------: | ------------: | -----------: | ------------: |
| Aon fhaidhle neo-cho-èifeachdach `.tar.xz` |      3.24 | ≥10.83 (1 ùine-thairis) |             - |       ≥3.34x |             - |
| Aon fhaidhle co-èifeachdach `.tar`      |      2.62 |  ≥8.67 (1 ùine-thairis) | ≥6.09 (1 ùine-thairis) |       ≥3.31x |        ≥2.33x |
| 2290 faidhle beaga às-phacaidte        |      2.51 | ≥10.68 (2 ùine-thairis) | ≥6.49 (1 ùine-thairis) |       ≥4.26x |        ≥2.59x |
| Meudachadh aig an deireadh +64 KiB         |      1.74 |           4.52 |          4.16 |        2.60x |         2.39x |
| Meudachadh sa mheadhan +64 KiB         |      1.42 |           4.08 |          3.74 |        2.88x |         2.64x |
