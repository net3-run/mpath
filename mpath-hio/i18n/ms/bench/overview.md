Ujian gelung balik tempatan (3 jenis pelaksanaan × 2 jenis senario): mpath secara keseluruhan kira-kira 1.5 kali ganda berbanding QUIC (daya pemprosesan aliran 1.68 kali ganda, P50 RTT 1.38 kali ganda), manakala daya pemprosesan aliran berbanding TCP ialah 0.07 kali ganda dan P50 RTT ialah 1.45 kali ganda.

![Perbandingan daya pemprosesan aliran dan RTT hujung ke hujung mpath-hio dengan pesaing](https://x-0.kdns.fr/y1QNoZmdA-MNGNat_CK9AHWiWcabbgpnSNzuT3tMEcM)

## Perbandingan dengan pesaing

### Daya pemprosesan aliran

Unit dalam jadual ialah `MiB/s`; lebih tinggi nilainya, lebih baik:

| Pelaksanaan  | Daya pemprosesan aliran | Berbanding mpath | Berbanding QUIC |
| ----- | -----: | ---------: | --------: |
| mpath |  278.4 |       1.00 |      1.68 |
| tcp   | 3846.4 |      13.82 |     23.23 |
| quinn |  165.6 |       0.59 |      1.00 |

### Kependaman pergi balik

Unit dalam jadual ialah `µs`; lebih rendah nilainya, lebih baik. Format berbanding QUIC/TCP ialah `nisbah P50 / nisbah P95`:

| Pelaksanaan  | P50 | P95 | Berbanding QUIC (P50/P95) | Berbanding TCP (P50/P95) |
| ----- | --: | --: | ------------------: | -----------------: |
| mpath |  29 |  41 |         0.73 / 0.76 |        1.45 / 1.41 |
| tcp   |  20 |  29 |         0.50 / 0.54 |        1.00 / 1.00 |
| quinn |  40 |  54 |         1.00 / 1.00 |        2.00 / 1.86 |

## Laluan panas dalaman

Ujian mikro Criterion pada mesin tunggal (Apple M2 Max (12 teras, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Laluan panas salinan sifar dan kumpulan halaman:

![Masa yang diambil oleh laluan panas salinan sifar dan kumpulan memori mpath-hio](https://x-0.kdns.fr/wMvU8or4ymoq3KBAC71TJjXrJBoCZXE87vsyIlL9Vn0)

Unit dalam jadual ialah `ns/op`; lebih rendah nilainya, lebih baik:

| Laluan                    |   Min |
| ----------------------- | -----: |
| Salinan sifar kongsi GRO 44 segmen    |  187.2 |
| Salinan GRO 44 segmen          | 1590.4 |
| Seal/open kumpulan halaman 1380 B   |  183.6 |
| Salinan longgokan seal/open 1380 B |  179.3 |

Penghantaran dan penerimaan pukal UDP 64×1380 mengambil masa 352.0 µs (239.3 MiB/s), RTT gelung balik TCP ialah 37.2 µs; setiap sesi roda pemasa mengambil masa 11.5 hingga 40.6 ns.

Lihat "Butiran Penilaian Prestasi" di akhir dokumen untuk pecahan lengkap.
