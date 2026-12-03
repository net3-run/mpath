Masa penilaian: 2026-12-01; Apple M2 Max (12 teras, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Kelewatan sata data

Unit dalam jadual `ns`, semakin kecil semakin baik; 1k pakej loopback dikira purata per pakej.

| Penanda aras                                   |      Purata |
| ------------------------ | ----------: |
| Pengekodan-nyahkod pengepala bingkai data      |        60.8 |
| Pengekodan-nyahkod bingkai ACK                 |       104.0 |
| 1k pakej loopback hantar/terima (setiap pakej) |     1,067.6 |
| 1 MiB susun semula empat laluan luar susunan   |   139,725.3 |
| 4 laluan 5% kehilangan pakej pemulihan SACK    | 1,610,945.6 |

### Kadar aliran sata data

Unit dalam jadual `GiB/s`, semakin besar semakin baik.

| Penanda aras                                 | Kadar aliran |
| ------------------------ | ----: |
| Pengekodan-nyahkod pengepala bingkai data    |        19.93 |
| 1 MiB susun semula empat laluan luar susunan |         6.99 |
| 4 laluan 5% kehilangan pakej pemulihan SACK  |         0.75 |

1k pakej loopback ialah 0.94 Mpps.

### Kaedah penilaian

Setiap penanda aras menjalani pemanasan 3 saat secara berasingan, kemudian mengumpul 100 sampel untuk nilai purata. Pengekodan-nyahkod pengepala bingkai dan ACK menggunakan muatan 1300 bait; pemulihan empat laluan tetap 5% kehilangan pakej dan jumlah 1.3 MB; susun semula luar susunan menggunakan mesej 1 MiB, setiap blok tiba secara luar susunan.

### Pengulangan semula

```sh
cargo bench -p mpath-core --bench core_hotpath
```
