Mahalliy halqada o'lchov (3 ta implementatsiya × 2 turdagi stsenariy): mpath QUIC ga nisbatan umumiy ko'rsatkich bo'yicha taxminan 1.5 baravar (oqim o'tkazuvchanligi 1.68 baravar, P50 RTT 1.38 baravar), TCP oqimi o'tkazuvchanligi bo'yicha 0.07 baravar, P50 RTT bo'yicha 1.45 baravar.

![mpath-hio uchdan-uchga oqim o'tkazuvchanligi va RTT bo'yicha raqobatchilar bilan taqqoslash](https://x-0.kdns.fr/y1QNoZmdA-MNGNat_CK9AHWiWcabbgpnSNzuT3tMEcM)

## Raqobatchilar bilan taqqoslash

### Oqim o'tkazuvchanligi

Jadvaldagi birlik `MiB/s`, qiymat qanchalik katta bo'lsa, shunchalik yaxshi:

| Implementatsiya  | Oqim o'tkazuvchanligi | mpath ga nisbatan | QUIC ga nisbatan |
| ----- | -----: | ---------: | --------: |
| mpath |  278.4 |       1.00 |      1.68 |
| tcp   | 3846.4 |      13.82 |     23.23 |
| quinn |  165.6 |       0.59 |      1.00 |

### Borib-qaytish kechikishi

Jadvaldagi birlik `µs`, qiymat qanchalik kichik bo'lsa, shunchalik yaxshi. QUIC/TCP ga nisbatan format `P50 nisbati / P95 nisbati`:

| Implementatsiya  | P50 | P95 | QUIC ga nisbatan (P50/P95) | TCP ga nisbatan (P50/P95) |
| ----- | --: | --: | ------------------: | -----------------: |
| mpath |  29 |  41 |         0.73 / 0.76 |        1.45 / 1.41 |
| tcp   |  20 |  29 |         0.50 / 0.54 |        1.00 / 1.00 |
| quinn |  40 |  54 |         1.00 / 1.00 |        2.00 / 1.86 |

## Ichki issiq yo'l

Bitta mashinada Criterion mikrobenchmarki (Apple M2 Max (12 yadro, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Nol nusxa ko'chirish va sahifa puli issiq yo'llari:

![mpath-hio nol nusxa ko'chirish va xotira puli issiq yo'llarining sarfi](https://x-0.kdns.fr/wMvU8or4ymoq3KBAC71TJjXrJBoCZXE87vsyIlL9Vn0)

Jadvaldagi birlik `ns/op`, qanchalik kichik bo'lsa, shunchalik yaxshi:

| Yo'l                    |   O'rtacha |
| ----------------------- | -----: |
| GRO umumiy nol nusxa ko'chirish, 44 segment    |  187.2 |
| GRO nusxa ko'chirish, 44 segment          | 1590.4 |
| Sahifa puli seal/open, 1380 B   |  183.6 |
| Uyumdan nusxa ko'chirish seal/open, 1380 B |  179.3 |

UDP 64×1380 ommaviy qabul/yuborish 352.0 µs (239.3 MiB/s), TCP halqasida RTT 37.2 µs; taymer sikli har bir sessiya uchun 11.5 dan 40.6 ns gacha.

To'liq taqsimot maqola oxiridagi «Unumdorlik baholash tafsilotlari» bo'limida keltirilgan.
