### Yerel döngü

Döngü bağlantısında ağ gecikmesi veya paket kaybı yoktur; protokol, karma ve disk maliyetini gözlemlemek için kullanılır. Test makinesi Apple M2 Max (12 çekirdek, 64 GiB), macOS 27.0.1'dir; `msync`, `serve` ve `sync` ile dört portlu UDP döngü modunda çalıştırılırken `rsync 3.5.2` yerel dizin kopyalaması gerçekleştirir. Her grup için 5 deneme yapılarak medyan değer alınır, aktarım öncesi ve sonrası tam SHA-256 doğrulaması yapılır ve hata ayıklama günlükleri kapatılır.

`rsync` artımlı senkronizasyonda `--no-whole-file --modify-window=-1` kullanılarak varsayılan saniye düzeyindeki değiştirme zamanlaması nedeniyle milisaniye düzeyindeki değişikliklerin gözden kaçması önlenir; `rsync` için `--delete`, `msync` için ise `--no-gitignore` kullanılarak `rsync` ile tam dizin uyumu sağlanır.

Tam senkronizasyon:

| Senaryo           | Dosya sayısı |   Veri hacmi |   msync | rsync -a | Süre oranı |
| :------------- | -----: | -------: | ------: | -------: | -----: |
| Tek dosya karma yük |   1002 | 1153 MiB | 1227 ms |  1645 ms |  1.34x |
| Küçük dosyalar         |   5000 |  9.6 MiB |  788 ms |   808 ms |  1.03x |
| Kaynak kod deposu       |   3009 | 62.5 MiB |  632 ms |   683 ms |  1.08x |
| crate kaynağı       |   8227 |  425 MiB | 2682 ms |  2383 ms |  0.89x |

Zirve bellek kullanımı:

| Senaryo           |   msync |   rsync |
| :------------- | ------: | ------: |
| Tek dosya karma yük | 568 MiB | 9.2 MiB |
| Küçük dosyalar         |  26 MiB | 9.3 MiB |
| Kaynak kod deposu       |  74 MiB |  10 MiB |
| crate kaynağı       |  85 MiB |  23 MiB |

Artımlı senkronizasyonda en büyük dosyada 4 KiB değiştirilmiştir; tek dosya senaryosunda ayrıca 1 MiB daha değiştirilmiştir:

| Senaryo           |        Değişiklik miktarı |   msync | rsync -a | Süre oranı |
| :------------- | ------------: | ------: | -------: | -----: |
| Tek dosya karma yük | 1 MiB + 4 KiB | 1131 ms |   927 ms |  0.82x |
| Kaynak kod deposu       |         4 KiB |   78 ms |   129 ms |  1.65x |
| crate kaynağı       |         4 KiB |   72 ms |   199 ms |  2.76x |

Tek dosya tam senkronizasyon senaryosunda `msync` kararlı durum hat boyutu yaklaşık 539 MiB iken `rsync` 1153 MiB orijinal veriyi aktarır; sıkıştırılabilir metinler zstd ile önemli ölçüde küçülürken, sıkıştırılamayan rastgele bloklar temel olarak orijinal boyutlarını korur. Artımlı senaryolarda `msync` yalnızca 24 ila 62 KiB arası blok özetlerini ve değiştirilen blokları aktarır; geri kalan bloklar yerel eski dosyalardan yeniden kullanılır.

Döngü bağlantısı geniş bant genişliğine ve neredeyse sıfır gecikmeye sahip olduğundan `rsync`'in yerel artımlı yeniden oluşturma performansı zaten yeterince hızlıdır; bu nedenle tek dosya artımlı senaryosunda `msync`, `rsync`'ten daha yavaştır. Genel ağ bağlantılarında artımlı senkronizasyonun darboğazı yerel disk değil, gidiş-dönüş gecikmesidir; bu durumda `msync`'in blok bazlı aktarımı ve yerel yeniden kullanımı daha avantajlıdır (bkz. önceki bölümdeki gerçek genel ağ verileri).

`msync`'in zirve bellek kullanımı `rsync`'ten daha yüksektir; bu durum temel olarak `hio`'nun alıcı sayfa havuzu ve `mpath`'in yoldaki penceresinden kaynaklanmaktadır. Mevcut durumda zirve değere göre ayarlanmıştır, ancak ileride yol MTU'su ve yoldaki bayt sayısına göre daraltılabilir.

Yeniden üretme:

```sh
./msync/bench/rsync_bench.py --runs 5 \
  --corpus repo=/var/tmp/msync-real/repo \
  --corpus crates=/var/tmp/msync-real/registry
```
