Masa penilaian: 2026-12-01; Apple M2 Max (12 teras, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Penghuraian VT

Unit dalam jadual ialah `MiB/s`, semakin besar semakin baik; input semuanya ialah satu bingkai skrin 200×60.

| Beban                                      | Daya pemprosesan |
| --------------------------- | -----: |
| SGR berulang                               |           1039.1 |
| ASCII tulen                                |            700.3 |
| ANSI/UTF-8 bercampur                       |            673.0 |
| Skrol spam                                 |            507.5 |
| CJK tulen                                  |            315.8 |
| CJK bercampur                              |            206.3 |
| ANSI/UTF-8 bercampur (memegang syot kilat) |            662.9 |

### Diff dan pemaparan

Unit dalam jadual ialah `µs`, semakin kecil semakin baik.

| Operasi                                           | Purata |
| ------------------------ | ----: |
| Pengekodan diff                                   |  19.67 |
| Pengekodan diff (menulis ke penimbal guna semula) |  19.90 |
| Diff pergi balik                                  |  51.40 |
| Penyahkodan diff                                  |  30.39 |
| Pemaparan ANSI                                    |  27.46 |
| Pengekodan diff sel tunggal                       |  0.419 |
| Pemaparan ANSI sel tunggal                        |  0.427 |
| Pengekodan diff skrol                             |  1.383 |
| Pemaparan ANSI skrol                              |  1.202 |

### Ramalan dan penyegerakan keadaan

Unit ramalan dalam jadual ialah `ns`, unit lain ialah `µs`.

| Penanda aras                                         | Purata |
| ---------------------- | ----: |
| Ramalan ketukan kekunci                              |   44.2 |
| Pengekodan diff kamus SSP                            |  47.91 |
| Penyusunan semula serpihan SSP tertib songsang 280 B |  88.01 |

### Kaedah penilaian

Penghuraian VT menyuap berulang bingkai 200×60 yang dijana terlebih dahulu, merangkumi ASCII tulen, CJK, SGR dan skrol spam; diff dan pemaparan diukur secara berasingan pada skrin penuh dan penulisan semula sel tunggal; ramalan mengukur satu ketukan kekunci yang dimasukkan ke baris gilir dan gema setempat; serpihan SSP mengukur pemampatan 40 bingkai dan penyusunan semula tertib songsang 280 bait.

### Pengeluaran semula

```sh
cargo bench -p bbb-term --bench term_hotpath
```
