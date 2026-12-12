Merentasi 7 kumpulan pautan awam sebenar (pengagregatan UDP 4 port, dibandingkan dengan `rsync`; pautan tamat masa dikira dalam purata geometri sepadan mengikut had bawah tamat masa `≥`):

![Perbandingan prestasi penghantaran awam berbilang hos msync](https://radicle.network/nodes/oak.radicle.garden/rad:zgk44J9zU8pRPnDKp728odrhXCbC/raw/msync/bench/chart.svg)

| Senario ujian                 | msync (s) |   rsync -a (s) | rsync -az (s) | Pecutan berbanding -a | Pecutan berbanding -az |
| :----------------------- | --------: | -------------: | ------------: | -----------: | ------------: |
| Fail tunggal tidak boleh dimampatkan `.tar.xz` |      3.24 | ≥10.83 (1 tamat masa) |             - |       ≥3.34x |             - |
| Fail tunggal boleh dimampatkan `.tar`      |      2.62 |  ≥8.67 (1 tamat masa) | ≥6.09 (1 tamat masa) |       ≥3.31x |        ≥2.33x |
| 2290 fail kecil dinyahmampat        |      2.51 | ≥10.68 (2 tamat masa) | ≥6.49 (1 tamat masa) |       ≥4.26x |        ≥2.59x |
| Peningkatan hujung +64 KiB         |      1.74 |           4.52 |          4.16 |        2.60x |         2.39x |
| Peningkatan pertengahan +64 KiB         |      1.42 |           4.08 |          3.74 |        2.88x |         2.64x |
