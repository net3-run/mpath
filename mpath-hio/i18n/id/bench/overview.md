Pengukuran loopback lokal (3 implementasi × 2 jenis skenario): mpath terhadap QUIC secara keseluruhan sekitar 1,5 kali (throughput aliran 1,68 kali, P50 RTT 1,38 kali), sedangkan terhadap TCP throughput aliran sebesar 0,07 kali dan P50 RTT sebesar 1,45 kali.

![Perbandingan pesaing throughput aliran dan RTT ujung-ke-ujung mpath-hio](https://x-0.kdns.fr/y1QNoZmdA-MNGNat_CK9AHWiWcabbgpnSNzuT3tMEcM)

## Perbandingan pesaing

### Throughput aliran

Satuan dalam tabel adalah `MiB/s`; semakin besar nilainya, semakin baik:

| Implementasi  | Throughput aliran | Relatif terhadap mpath | Relatif terhadap QUIC |
| ----- | -----: | ---------: | --------: |
| mpath |  278.4 |       1.00 |      1.68 |
| tcp   | 3846.4 |      13.82 |     23.23 |
| quinn |  165.6 |       0.59 |      1.00 |

### Latensi bolak-balik

Satuan dalam tabel adalah `µs`; semakin kecil nilainya, semakin baik. Format relatif terhadap QUIC/TCP adalah `rasio P50 / rasio P95`:

| Implementasi  | P50 | P95 | Relatif terhadap QUIC (P50/P95) | Relatif terhadap TCP (P50/P95) |
| ----- | --: | --: | ------------------: | -----------------: |
| mpath |  29 |  41 |         0.73 / 0.76 |        1.45 / 1.41 |
| tcp   |  20 |  29 |         0.50 / 0.54 |        1.00 / 1.00 |
| quinn |  40 |  54 |         1.00 / 1.00 |        2.00 / 1.86 |

## Jalur panas internal

Microbenchmark Criterion pada satu mesin (Apple M2 Max (12 inti, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Jalur panas zero-copy dan page pool:

![Waktu yang dibutuhkan jalur panas zero-copy dan memory pool mpath-hio](https://x-0.kdns.fr/wMvU8or4ymoq3KBAC71TJjXrJBoCZXE87vsyIlL9Vn0)

Satuan dalam tabel adalah `ns/op`; semakin kecil, semakin baik:

| Jalur                    |   Rata-rata |
| ----------------------- | -----: |
| Zero-copy bersama GRO 44 segmen    |  187,2 |
| Penyalinan GRO 44 segmen          | 1590,4 |
| seal/open page pool 1380 B   |  183,6 |
| Penyalinan heap seal/open 1380 B |  179,3 |

Pengiriman dan penerimaan batch UDP 64×1380 352,0 µs (239,3 MiB/s), RTT loopback TCP 37,2 µs; timer wheel per sesi 11,5 hingga 40,6 ns.

Rincian lengkap per item lihat di akhir dokumen 「Rincian evaluasi kinerja」.
