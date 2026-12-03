Waktu evaluasi: 2026-12-01; Apple M2 Max (12 inti, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Parsing VT

Satuan dalam tabel adalah `MiB/s`, semakin besar semakin baik; semua input berupa satu frame layar 200×60.

| Beban                                        | Throughput |
| --------------------------- | -----: |
| SGR berulang                                 |     1039.1 |
| ASCII murni                                  |      700.3 |
| ANSI/UTF-8 campuran                          |      673.0 |
| Pengguliran layar                            |      507.5 |
| CJK murni                                    |      315.8 |
| CJK campuran                                 |      206.3 |
| ANSI/UTF-8 campuran (snapshot dipertahankan) |      662.9 |

### Diff dan Rendering

Satuan dalam tabel adalah `µs`, semakin kecil semakin baik.

| Operasi                                         | Rata-rata |
| ------------------------ | ----: |
| Pengkodean diff                                 |     19.67 |
| Pengkodean diff (menulis ke buffer pakai ulang) |     19.90 |
| Round-trip diff                                 |     51.40 |
| Pendekodean diff                                |     30.39 |
| Rendering ANSI                                  |     27.46 |
| Pengkodean diff satu sel                        |     0.419 |
| Rendering ANSI satu sel                         |     0.427 |
| Pengkodean diff pengguliran                     |     1.383 |
| Rendering ANSI pengguliran                      |     1.202 |

### Prediksi dan Sinkronisasi Status

Satuan prediksi dalam tabel adalah `ns`, sedangkan satuan lainnya adalah `µs`.

| Benchmark                                                | Rata-rata |
| ---------------------- | ----: |
| Prediksi penekanan tombol                                |      44.2 |
| Pengkodean diff kamus SSP                                |     47.91 |
| Penyusunan ulang fragmen SSP dalam urutan terbalik 280 B |     88.01 |

### Metodologi Evaluasi

Parsing VT dilakukan dengan memasukkan frame 200×60 yang telah dibuat sebelumnya secara berulang, mencakup ASCII murni, CJK, SGR, dan pengguliran layar; diff dan rendering diukur secara terpisah pada layar penuh dan penulisan ulang satu sel; prediksi mengukur satu penekanan tombol yang dimasukkan ke antrean beserta echo lokal; pengujian fragmen SSP mengukur kompresi 40 frame dan penyusunan ulang 280 byte dalam urutan terbalik.

### Reproduksi

```sh
cargo bench -p bbb-term --bench term_hotpath
```
