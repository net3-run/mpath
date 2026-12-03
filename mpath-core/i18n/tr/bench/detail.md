Test tarihi: 2026-12-01; Apple M2 Max (12 çekirdek, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Veri Düzlemi Gecikmesi

Tablodaki birimler `ns`, ne kadar düşükse o kadar iyi; 1k paket döngüsel iletim, paket başına ortalanır.

| Referans                                     |    Ortalama |
| ------------------------ | ----------: |
| Veri çerçevesi başlığı kodlama/çözme         |        60.8 |
| ACK çerçevesi kodlama/çözme                  |       104.0 |
| 1k paket döngüsel alım-verim (paket başına)  |     1,067.6 |
| 1 MiB dört yollu sırasız yeniden birleştirme |   139,725.3 |
| 4 yol %5 paket kaybı SACK kurtarma           | 1,610,945.6 |

### Veri Düzlemi Verimi

Tablodaki birimler `GiB/s`, ne kadar yüksekse o kadar iyi.

| Referans                                     | Verim |
| ------------------------ | ----: |
| Veri çerçevesi başlığı kodlama/çözme         | 19.93 |
| 1 MiB dört yollu sırasız yeniden birleştirme |  6.99 |
| 4 yol %5 paket kaybı SACK kurtarma           |  0.75 |

1k paket döngüsel iletim 0.94 Mpps'dir.

### Test Yöntemi

Her referans bağımsız olarak 3 saniye ön ısıtma yapılır, ardından 100 örnek toplanarak ortalama alınır. Çerçeve başlığı ve ACK kodlama/çözme için 1300 bayt yük kullanılır; dört yollu kurtarma sabit %5 paket kaybı ve 1.3 MB toplam ile gerçekleştirilir; sırasız yeniden birleştirme 1 MiB mesaj kullanır ve her blok sırasız olarak varır.

### Yeniden Üretim

```sh
cargo bench -p mpath-core --bench core_hotpath
```
