Değerlendirme zamanı: 2026-12-01; Apple M2 Max (12 çekirdek, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### VT Ayrıştırma

Tablodaki birim `MiB/s`, ne kadar yüksekse o kadar iyi; tüm girişler 200×60 ekranın bir karesidir.

| Yük                                      |   Akış |
| --------------------------- | -----: |
| Tekrarlayan SGR                          | 1039.1 |
| Saf ASCII                                |  700.3 |
| Karma ANSI/UTF-8                         |  673.0 |
| Kaydırmalı ekran                         |  507.5 |
| Saf CJK                                  |  315.8 |
| CJK karma                                |  206.3 |
| Karma ANSI/UTF-8 (anlık görüntü tutulur) |  662.9 |

### Fark ve Çizim

Tablodaki birim `µs`, ne kadar düşükse o kadar iyi.

| İşlem                                           | Ortalama |
| ------------------------ | ----: |
| Fark kodlama                                    |    19.67 |
| Fark kodlama (yeniden kullanım tamponuna yazma) |    19.90 |
| Fark gidiş-dönüş                                |    51.40 |
| Fark çözümleme                                  |    30.39 |
| ANSI çizim                                      |    27.46 |
| Tek hücre fark kodlama                          |    0.419 |
| Tek hücre ANSI çizim                            |    0.427 |
| Kaydırmalı fark kodlama                         |    1.383 |
| Kaydırmalı ANSI çizim                           |    1.202 |

### Tahmin ve Durum Senkronizasyonu

Tablodaki tahmin birimi `ns`, diğer birimler `µs`.

| Baz                                         | Ortalama |
| ---------------------- | ----: |
| Tuş tahmini                                 |     44.2 |
| SSP sözlük fark kodlama                     |    47.91 |
| SSP parça ters sıralı yeniden derleme 280 B |    88.01 |

### Değerlendirme Yöntemi

VT ayrıştırma, önceden oluşturulmuş 200×60 karelere tekrar tekrar beslenerek saf ASCII, CJK, SGR ve kaydırmalı ekranı kapsar; fark ve çizim, tam ekran ile tek hücre değişikliği üzerinde ayrı ayrı ölçülür; tahmin, tek tuşun kuyruğa alınması ve yerel yankıyı ölçer; SSP parçaları, 40 kare sıkıştırma ve 280 baytlık ters sıralı yeniden derlemeyi ölçer.

### Tekrar Üretme

```sh
cargo bench -p bbb-term --bench term_hotpath
```
