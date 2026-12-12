Melintasi 7 tautan publik nyata (agregasi UDP 4 port, dibandingkan dengan `rsync`; tautan timeout dihitung berdasarkan batas bawah timeout ke dalam rata-rata geometris dengan standar yang sama `≥`):

![Perbandingan kinerja transmisi publik multi-host msync](https://radicle.network/nodes/oak.radicle.garden/rad:zgk44J9zU8pRPnDKp728odrhXCbC/raw/msync/bench/chart.svg)

| Skenario pengujian | msync (s) |   rsync -a (s) | rsync -az (s) | Percepatan relatif -a | Percepatan relatif -az |
| :----------------------- | --------: | -------------: | ------------: | -----------: | ------------: |
| Satu file `.tar.xz` yang tidak dapat dikompresi |      3.24 | ≥10.83 (1 timeout) |             - |       ≥3.34x |             - |
| Satu file `.tar` yang dapat dikompresi |      2.62 |  ≥8.67 (1 timeout) | ≥6.09 (1 timeout) |       ≥3.31x |        ≥2.33x |
| 2290 file kecil yang diekstrak |      2.51 | ≥10.68 (2 timeout) | ≥6.49 (1 timeout) |       ≥4.26x |        ≥2.59x |
| Inkremental di ekor +64 KiB |      1.74 |           4.52 |          4.16 |        2.60x |         2.39x |
| Inkremental di tengah +64 KiB |      1.42 |           4.08 |          3.74 |        2.88x |         2.64x |
