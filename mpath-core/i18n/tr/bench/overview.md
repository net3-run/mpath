Tek makinede Criterion mikro kıyaslaması (Apple M2 Max (12 çekirdek, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Veri düzlemi aktarım hızı:

![mpath-core veri düzlemi sıcak yolu aktarım hızı](https://x-0.kdns.fr/G-rgqcejc-5XKwTs5fJg4t6G2HHV-ksXrOOA3lrN8fU)

Tablodaki birim `GiB/s`; değer ne kadar yüksekse o kadar iyidir:

| İş yükü                                        | Aktarım hızı |
| ------------------------ | ----: |
| Veri çerçevesi başlığı kodlama/çözme           |        19.93 |
| 1 MiB dört yollu sıra dışı yeniden birleştirme |         6.99 |
| 4 yollu %5 paket kaybıyla SACK kurtarma        |         0.75 |

Tek işlem: çerçeve başlığı kodlama/çözme 60.8 ns, ACK kodlama/çözme 104.0 ns; 1k paketlik geri döngü 1.07 ms (1.07 µs/paket).
