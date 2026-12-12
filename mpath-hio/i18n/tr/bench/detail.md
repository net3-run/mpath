### Yerel uçtan uca karşılaştırma

Değerlendirme ortamı: Apple M2 Max (12 çekirdek, 64 GiB), macOS aarch64; parity `0x325c8c49406cb3d4`.

#### Akış bant genişliği

Tablodaki birim `MiB/s`; değer ne kadar yüksekse o kadar iyidir. Göreceli kat, mevcut uygulamanın ilgili temel uygulamaya bölünmesiyle elde edilir:

| Uygulama  | stream | mpath'e göre | tcp'ye göre | quinn'e göre |
| ----- | -----: | ---------: | -------: | ---------: |
| mpath |  278.4 |       1.00 |     0.07 |       1.68 |
| tcp   | 3846.4 |      13.82 |     1.00 |      23.23 |
| quinn |  165.6 |       0.59 |     0.04 |       1.00 |

#### Gidiş-dönüş gecikmesi

Tablodaki birim `µs`; değer ne kadar düşükse o kadar iyidir:

| Uygulama  | P50 | P95 | mpath P50'ye göre | mpath P95'e göre |
| ----- | --: | --: | -------------: | -------------: |
| mpath |  29 |  41 |           1.00 |           1.00 |
| tcp   |  20 |  29 |           0.69 |           0.71 |
| quinn |  40 |  54 |           1.38 |           1.32 |

Tekrarlanabilir komutlar:

```sh
cargo bench -p mpath-hio --bench hio_compare -- --json
```

Orijinal veriler: [mpath-hio/bench/data/local.json](https://atomgit.com/net3/mpath/tree/main/mpath-hio/bench/data/local.json).

### Dahili sıcak yol

Değerlendirme zamanı: 2026-12-01; Apple M2 Max (12 çekirdek, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

#### Sıfır kopyalama ve sayfa havuzu

Tablodaki gecikme birimi `ns`, bant genişliği birimi `GiB/s`.

| Yol                      |   Gecikme |  Bant genişliği |
| ----------------------- | -----: | ----: |
| GRO paylaşımlı sıfır kopyalama 44 parça    |  187.2 | 302.0 |
| GRO kopyalama 44 parça          | 1590.4 |  35.6 |
| Sayfa havuzu seal/open 1380 B   |  183.6 |   7.0 |
| Yığın kopyalama seal/open 1380 B |  179.3 |   7.2 |

GRO bant genişliği, dilimleme veya kopyalanan bayt sayısına göre hesaplanmıştır ve sonraki protokol işlemlerini içermez; sayfa havuzu ve yığın yollarının her ikisi de bir tam seal/open işlemi içerir.

#### Zamanlanmış döngü

Tablodaki toplam süre birimi `ns`; oturum başına süre, oturum sayısına göre eşit olarak paylaştırılmıştır.

| Oturum sayısı |    Toplam süre | Oturum başına |
| ------ | --------: | -----: |
| 1      |      40.6 |   40.6 |
| 64     |     831.8 |   13.0 |
| 1024   |  12,930.3 |   12.6 |
| 10000  | 115,319.5 |   11.5 |

#### UDP ve TCP

Tablodaki gecikme birimi `µs`, bant genişliği birimi `MiB/s`.

| Temel ölçüm                 |  Gecikme |  Bant genişliği |
| -------------------- | ----: | ----: |
| UDP 64×1380 toplu gönderme-alma | 352.0 | 239.3 |
| TCP döngü içi gidiş-dönüş 1380 B  |  37.2 |  70.8 |

#### Değerlendirme yöntemi

GRO paylaşımlı yolu yalnızca 44 parçalı büyük paketi dilimler, kopyalama yolu ise aynı bayt miktarını kopyalar; sayfa havuzu ve yığın yollarının her ikisi de bir kez 1380 baytlık seal/open işlemi gerçekleştirir. UDP temel ölçümü her turda 64 adet 1380 baytlık veri paketi gönderir ve hepsini geri alır; TCP temel ölçümü döngü içi bağlantıda bir gidiş-dönüş tamamlar; zamanlanmış döngü ise 1, 64, 1024 ve 10000 oturum sayılarında birer kez upsert ve sona erme taraması yürütür.

#### Tekrarlanabilirlik

```sh
cargo bench -p mpath-hio --bench hio_hotpath
```
