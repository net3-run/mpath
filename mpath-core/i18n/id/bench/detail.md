Waktu pengujian: 2026-12-01; Apple M2 Max (12 core, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Latensi Data Plane

Unit dalam tabel `ns`, semakin kecil semakin baik; loopback 1k paket dirata-ratakan per paket.

| Benchmark                                   |   Rata-rata |
| ------------------------ | ----------: |
| Kodek header frame data                     |        60.8 |
| Kodek frame ACK                             |       104.0 |
| Kirima terima loopback 1k paket (per paket) |     1,067.6 |
| Reassembly acak 1 MiB 4 jalur               |   139,725.3 |
| Pemulihan SACK 4 jalur 5% hilang paket      | 1,610,945.6 |

### Throughput Data Plane

Unit dalam tabel `GiB/s`, semakin besar semakin baik.

| Benchmark                              | Throughput |
| ------------------------ | ----: |
| Kodek header frame data                |      19.93 |
| Reassembly acak 1 MiB 4 jalur          |       6.99 |
| Pemulihan SACK 4 jalur 5% hilang paket |       0.75 |

Loopback 1k paket adalah 0.94 Mpps.

### Metode Pengujian

Setiap benchmark melakukan warm-up mandiri 3 detik, lalu mengambil 100 sampel untuk rata-rata. Kodek header dan ACK menggunakan payload 1300 byte; pemulihan 4 jalur menggunakan 5% hilang paket dan total 1.3 MB tetap; reassembly acak menggunakan pesan 1 MiB dengan setiap blok tiba secara acak.

### Reproduksi

```sh
cargo bench -p mpath-core --bench core_hotpath
```
