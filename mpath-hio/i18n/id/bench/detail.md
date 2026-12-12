### Perbandingan end-to-end lokal

Lingkungan evaluasi: Apple M2 Max (12 core, 64 GiB), macOS aarch64; parity `0x325c8c49406cb3d4`.

#### Throughput aliran

Satuan dalam tabel `MiB/s`, semakin besar nilainya semakin baik. Kelipatan relatif adalah hasil pembagian implementasi saat ini dengan implementasi acuan yang sesuai:

| Implementasi  | stream | relatif terhadap mpath | relatif terhadap tcp | relatif terhadap quinn |
| ----- | -----: | ---------: | -------: | ---------: |
| mpath |  278.4 |       1.00 |     0.07 |       1.68 |
| tcp   | 3846.4 |      13.82 |     1.00 |      23.23 |
| quinn |  165.6 |       0.59 |     0.04 |       1.00 |

#### Latensi bolak-balik

Satuan dalam tabel `µs`, semakin kecil nilainya semakin baik:

| Implementasi  | P50 | P95 | relatif terhadap mpath P50 | relatif terhadap mpath P95 |
| ----- | --: | --: | -------------: | -------------: |
| mpath |  29 |  41 |           1.00 |           1.00 |
| tcp   |  20 |  29 |           0.69 |           0.71 |
| quinn |  40 |  54 |           1.38 |           1.32 |

Perintah reproduksi:

```sh
cargo bench -p mpath-hio --bench hio_compare -- --json
```

Data mentah: [mpath-hio/bench/data/local.json](https://atomgit.com/net3/mpath/tree/main/mpath-hio/bench/data/local.json).

### Jalur panas internal

Waktu evaluasi: 2026-12-01; Apple M2 Max (12 core, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

#### Zero-copy dan pool halaman

Satuan latensi dalam tabel `ns`, satuan throughput `GiB/s`.

| Jalur                    |   Latensi |  Throughput |
| ----------------------- | -----: | ----: |
| GRO berbagi zero-copy 44 segmen    |  187.2 | 302.0 |
| GRO menyalin 44 segmen          | 1590.4 |  35.6 |
| Pool halaman seal/open 1380 B   |  183.6 |   7.0 |
| Penyalinan heap seal/open 1380 B |  179.3 |   7.2 |

Throughput GRO dihitung berdasarkan jumlah byte yang diiris atau disalin, tidak termasuk pemrosesan protokol selanjutnya; jalur pool halaman dan heap masing-masing mencakup satu kali seal/open lengkap.

#### Roda terukur waktu

Satuan total waktu dalam tabel `ns`, waktu per sesi dihitung merata-rata berdasarkan jumlah sesi.

| Jumlah sesi |    Total waktu | per sesi |
| ------ | --------: | -----: |
| 1      |      40.6 |   40.6 |
| 64     |     831.8 |   13.0 |
| 1024   |  12,930.3 |   12.6 |
| 10000  | 115,319.5 |   11.5 |

#### UDP dan TCP

Satuan latensi dalam tabel `µs`, satuan throughput `MiB/s`.

| Acuan                 |  Latensi |  Throughput |
| -------------------- | ----: | ----: |
| UDP 64×1380 kirim-terima massal | 352.0 | 239.3 |
| TCP bolak-balik loopback 1380 B  |  37.2 |  70.8 |

#### Metode evaluasi

Jalur berbagi GRO hanya mengiris 44 segmen paket super, sedangkan jalur penyalinan menyalin jumlah byte yang sama; jalur pool halaman dan heap masing-masing menyelesaikan satu kali seal/open berukuran 1380 byte. Acuan UDP mengirimkan 64 datagram 1380 byte setiap putaran dan menerima semuanya kembali; acuan TCP menyelesaikan satu kali bolak-balik pada koneksi loopback; roda terukur waktu menjalankan upsert dan pemindaian kedaluwarsa masing-masing sekali pada 1, 64, 1024, dan 10000 sesi.

#### Reproduksi

```sh
cargo bench -p mpath-hio --bench hio_hotpath
```
