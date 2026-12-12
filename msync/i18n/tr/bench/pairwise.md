### Genel ağ yönlü bağlantıları

Doğrudan bağlanabilen genel ağ ana bilgisayarları arasında yönlü bağlantılar için ikili karşılaştırmalı testler yapılır: her bağlantı bağımsız olarak bir kez konuşlandırılır, ardından en fazla 5 senaryo sırayla çalıştırılır; böylece "aynı makinenin hem istemci hem de sunucu olarak kullanılması" kaynaklı önbellek sapmaları önlenir. Toplam 11 bağlantı ve 48 geçerli senaryo bulunmaktadır; diğer kombinasyonlar güvenlik duvarı, NAT veya SSH zaman aşımı nedeniyle dahil edilmemiştir.

Test parametreleri: 4 portlu UDP birleştirme, `highspeed` tıkanıklık kontrolü, `--no-gitignore`; karşı uç `msync serve --once`, istemci `msync push`. `rsync` komutunda `-a` kullanılmış olup `msync` ile aynı konuşlandırılmış metin ağacı kullanılmaktadır. Tek seferlik zaman aşımı üst sınırı 30 s; zaman aşımı "zaman aşımı kazanan" olarak kaydedilir, sahte değer oluşturulmaz.

#### Bağlantı genel bakışı

| Bağlantı | Senaryo sayısı | msync toplam | rsync toplam | Toplam hızlanma | Senaryo bazlı geometrik ortalama |
| :-------- | -----: | ---------: | ---------: | -------: | -------------: |
| c1→sea    |      5 |     30.09s |     95.78s |    3.18x |          3.14x |
| c2→n1     |      5 |     21.87s |     79.64s |    3.64x |          3.70x |
| c3→sea    |      5 |     30.18s |     82.54s |    2.74x |          2.69x |
| local→sea |      5 |      2.94s |      6.72s |    2.28x |          2.13x |
| s1→n1     |      5 |     19.27s |     40.81s |    2.12x |          2.10x |
| c2→sea    |      5 |     33.39s |     95.28s |    2.85x |          2.84x |
| s1→sea    |      5 |     40.37s |     89.59s |    2.22x |          2.18x |
| c1→n1     |      4 |     16.89s |     33.97s |    2.01x |          2.00x |
| n1→sea | 3 | 41.64s | zaman aşımı | zaman aşımı kazanan | - |
| c3→n1     |      5 |     20.86s |     80.35s |    3.85x |          3.88x |
| sea→n1    |      1 |      6.87s |      7.94s |    1.16x |          1.16x |

#### Senaryo bazlı hızlanma oranları

`s1_xz`: yaklaşık 16 MiB sıkıştırılamayan `.tar.xz`; `s2_tar`: yaklaşık 18 MiB sıkıştırılabilir `.tar`; `s3_small`: yaklaşık 2000 küçük dosya; `s4_inc_tail` / `s5_inc_mid`: mevcut kopyanın sonuna 64 KiB son ekleme / ortasına 64 KiB ara ekleme.

| Bağlantı | s1_xz | s2_tar | s3_small | s4_inc_tail | s5_inc_mid |
| :-------- | ----: | -----: | -------: | ----------: | ---------: |
| c1→sea    | 3.53x |  3.50x |    3.53x |       2.53x |      2.76x |
| c2→n1     | 4.37x |  2.76x |    2.97x |       4.22x |      4.60x |
| c3→sea    | 2.39x |  3.89x |    2.60x |       2.14x |      2.73x |
| local→sea | 1.33x |  6.81x |    3.02x |       1.45x |      1.10x |
| s1→n1     | 2.25x |  2.86x |    1.45x |       2.24x |      1.97x |
| c2→sea    | 3.68x |  2.51x |    2.40x |       3.09x |      2.67x |
| s1→sea    | 3.08x |  2.13x |    1.96x |       2.34x |      1.63x |
| c1→n1 | 1.82x | 2.03x | 2.21x | 1.98x | — |
| n1→sea | zaman aşımı | zaman aşımı | zaman aşımı | — | — |
| c3→n1     | 4.17x |  4.12x |    3.06x |       3.56x |      4.69x |
| sea→n1 | 1.16x | — | — | — | — |

#### Veriler ne anlama geliyor?

1. Yüksek RTT ve paket kaybı olan bağlantılar asıl mücadele alanıdır. c1→sea, c2→n1, c3→n1 gibi kıtalararası bağlantılar 2,5–4,7 kat arasında istikrarlı bir performans göstermektedir; n1→sea yönünde rsync'in üç senaryosu da 30 s zaman aşımına uğramış, msync ise 13–15 s içinde tamamlanmıştır. Bu durum, tek bir TCP bağlantısının yüksek BDP ile rastgele paket kaybının birleştiği durumlarda yetersiz kaldığını, ancak çok portlu UDP birleştirme ile BBR tarzı bant genişliği algılamanın hâlâ ilerleyebildiğini göstermektedir.
2. Düşük RTT'li bağlantılarda kazanç daralmaktadır. local→sea yönündeki son/ara eklemelerde hızlanma yalnızca 1,10–1,45 kat, sea→n1 yönündeki sıkıştırılamayan tek dosyada 1,16 kat olarak ölçülmüştür. RTT düşük olduğunda rsync'in işlem hattı henüz RTT tarafından kısıtlanmamışken, msync'in el sıkışma, bağlantı kurma ve blok bazlı onaylama işlemleri sabit maliyet haline gelmektedir; bu bir bant genişliği darboğazı değil, küçük görevlerin maliyet paylaştırılması sorunudur.
3. Küçük dosya senaryoları, hat hızından çok dizin indeksine bağlıdır. s3_small, test edilebilen 9 bağlantıda 1,45–3,53 kat hızlanma sağlamış, ancak bu oran aynı bağlantılardaki büyük dosyalara göre daha düşüktür; 2000 dosyanın parçalanması, özet çıkarımı ve dosya dosya diske yazılması önemli bir zaman payı kaplamaktadır. Devam eden optimizasyonlarda daha fazla port eklemek yerine dizin ve diske yazma işlem hatları önceliklendirilmelidir.
4. Ekleme senaryoları hâlâ "önce özet karşılaştırma" kısıtlamasına tabidir. Yalnızca 64 KiB ekleme yapıldığında bile msync tüm indeksi taramak zorundadır; 3–7 saniye süren büyük dosya aktarımlarında bu maliyet paylaştırıldığında hâlâ 1,6–3,1 kat hızlanma sağlansa da mutlak süre artık indeks tarama işlemi tarafından belirlenmektedir.

#### Darboğazlar ve simülasyon

Tek bir makine üzerindeki iki ağ ad alanı arasında `tc netem` ile 100 ms RTT ve rastgele paket kaybı (her yönde %1) enjekte edilerek genel ağ gürültüsü izole edildikten sonra darboğazlar yeniden oluşturulmuştur:

| Deney | Sonuç | Yorum |
| :------------------------------------------- | :------------------------------------------------------- | :------------------------------------ |
| %0 paket kaybı, 10 / 16 MSS | 1,55 s / 1,46 s | 16 MSS %6 daha hızlı; hâlâ rsync'ten 1,58 kat daha hızlı |
| %0 paket kaybı, 20 / 32 MSS | 1,41 s / 1,34 s | Temiz bağlantıda daha hızlı, ancak aşağıdaki iki deneye bakınız |
| 32 MSS + yol karakuyu | PMTUD geri çekilmesi 0,26 s → ~3 s | Küçük paket onay ping'i eklendikten sonra 0,26 s'e geri döndü |
| 24 MSS ve üzeri + 128 KiB çoklu yol | hio dört yollu testi başarısız | Küçük aktarımlar tek bir yola sıkışıyor; 24 MSS ve üzeri kullanılmıyor |
| %1 paket kaybı, 10 / 16 / 20 MSS | 1,64 / 1,53 / 1,50 s | 16 MSS %7 daha hızlı |
| %5 paket kaybı, 10 / 16 / 20 MSS | 1,82 / 1,68 / 1,97 s | 20 MSS'te ani paket kayıpları görülüyor; 16 MSS en kararlı |
| %0 paket kaybı, aynı bağlantıda rsync | 2,31 s | 16 MSS 1,58 kat daha hızlı |
| %1 paket kaybı, aynı bağlantıda rsync                        | 2.78 s                                                   | 16 MSS 1.82 kat daha hızlı                     |
| %1 paket kaybı, `highspeed` / `balanced` / `smooth` | 80 / 4.9 / 3.65 Mbps                                     | Paket kaybı altında yalnızca `highspeed` kullanılabilir           |
| %5 paket kaybı, 1 / 2 / 4 port                      | 30 / 59 / 70 Mbps（4.26 / 2.14 / 1.82 s）                | 4 port en iyi; 1 port rsync'ten 3.64 s daha yavaş |
| %1 paket kaybı, 4 / 8 port                          | 1.55 s / 1.62 s                                          | 8 portta kazanç yok, 4 port seviyesinde kalıyor             |
| %1 paket kaybı, FEC 0 / 1 / 2 eşlik paketi                | 1.64 s / 3.50 s / 2.50 s；çevrimiçi bayt 16.7 / 30.5 / 49.7 MB | FEC istikrarlı kazanç sağlamıyor, aksine pencere ve yedeklilik nedeniyle yavaşlatıyor    |

Buna dayanarak iki destekleyici değişiklik hayata geçirildi:

- `PmtudState`, art arda 3 büyük paket kaybolduğunda ve yakın zamanda küçük paket ACK'si almadığında, MTU'dan küçük bir Ping gönderir; Pong aldığında bu yolu “küçük paketlere ulaşılabilir” olarak işaretler, böylece kara delik hızla geri döner ve artık uygulama katmanındaki küçük paket trafiğine bağlı kalmaz. Düzeltmeden önce 32 MSS, `mixed_traffic_blackhole` geri dönüşünü 0.26 s'den yaklaşık 3 s'ye çekiyordu; düzeltmeden sonra 0.26 s'ye geri döndü ve `general_loss` da yanlış değerlendirme yapmıyor.
- `msync` senkronizasyon oturumu 16 MSS alır, `mpath-core` kütüphanesi varsayılan olarak IW10'da kalır; böylece senkronize olmayan çağıranlar etkilenmez. 20 MSS, %0 paket kaybında daha hızlıdır (1.41 s), ancak %5 paket kaybında 1.97 s'ye geriler; 24 MSS ve üzeri, 128 KiB'lik aktarımı tek bir yola sıkıştırır. 16 MSS, %0/%1/%5 paket kaybında sırasıyla %6/%7/%8 daha hızlıdır ve dört yol da hâlâ dengeli kullanılır.

FEC de aynı şekilde geri çekiliyor: %1 paket kaybında 1/2 eşlik paketi çevrimiçi baytı 1.8/3.0 katına çıkarıyor, tamamlama süresi ise 1.64 s'den 3.50/2.50 s'ye çıkıyor; mevcut kodda istikrarlı bir kullanım aralığı olmadığından, yanlış kullanımı önlemek için `--fec-parity` parametresine dahil edilmiyor.

Nihai sonuç: `highspeed` + 4 port + 16 MSS şu anda en kararlı kombinasyondur; daha büyük başlangıç penceresi yalnızca temiz bağlantılarda avantajlıdır, paket kaybı veya çok yollu küçük aktarımlarla karşılaşıldığında geriler. Bu turda referans alınabilirlik (tek kurulumla tüm matrisi çalıştırma, bağlantı bazlı hata ayıklama, kısmi sonuçların kalıcı hale getirilmesi, rsync daemon yeniden denemeleri) ve PMTUD küçük paket onayı hayata geçirildi; FEC parametresi dahil edilmedi.

#### Gerçek bağlantı A/B

Genel internet bağlantılarında aynı 15.13 MiB sıkıştırılamayan dosya ile 10 MSS ve 16 MSS istemcileri dönüşümlü olarak çalıştırıldı; her grupta 5 tur, sunucu aynı sürümde tutuldu ve senkronizasyon motorunun `elapsed_ms` değeri alındı:

| Bağlantı   | 10 MSS medyanı | 16 MSS medyanı | Eşleştirilmiş geometrik ortalama | Kazanç sayısı |
| :----- | ----------: | ----------: | -----------: | ---: |
| c1→sea |     3783 ms |     3550 ms |        1.08x |  4/5 |
| c2→n1  |     1142 ms |     1091 ms |       1.035x |  4/5 |

İki bağlantının ölçülen paket kaybı oranları sırasıyla %9–27 ve %5–12 olup, simülasyondaki %1'den çok daha yüksektir; ancak 16 MSS yine de 5 turun 4'ünde daha hızlıdır, bu da kazancın yalnızca temiz bağlantılara özgü olmadığını gösterir. Her grupta birer tur geri çekilme yaşandı; bu, genel internet dalgalanmasına bağlıdır ve sürekli bir eğilim yoktur.

#### n1→c1 çekme yönü A/B（2026-11）

Yalnızca `push` test etmenin yönsel sapmaya yol açmasını önlemek için, `msync pull` ve `rsync` daemon kullanılarak aynı genel internet ana bilgisayarları arasında çekme karşılaştırması yapıldı. Sunucu n1, 132 MiB'lik bir veri kümesine sahiptir (128 MiB sıkıştırılamayan `rand.bin` + 1000 adet 4 KiB'lik küçük dosya); istemci c1 her turda hedef dizini temizleyip yeniden çeker; msync 4 UDP portu, rsync ise tek bir TCP bağlantısı kullanır. Her grup dönüşümlü olarak 3 tur çalıştırıldı, medyan değer alındı; ölçüme süreç başlatma ve diske yazma dahildir.

| Senaryo                   | msync medyanı | rsync medyanı |  Hızlandırma |           msync çevrimiçi bayt |
| :--------------------- | ---------: | ---------: | ----: | -----------------------: |
| Tam 132 MiB           |    4846 ms |   14611 ms | 3.02x |                 138.5 MB |
| Yalnızca 1000 küçük dosya       |     953 ms |    9381 ms | 9.84x |                   4.2 MB |
| Mevcut kopya, uzakta 1 MiB değişti |    1078 ms |    9860 ms | 9.15x | 1.86 MB（132.4 MB yeniden kullanıldı） |

Üç gözlem:

1. Büyük dosyanın tam çekimi yaklaşık 3 kat hızda istikrarlıdır; üç tur sırasıyla 5129 / 4690 / 4846 ms, rsync ise 13325 / 14611 / 15105 ms'dir; sonucu domine eden tek bir anormal tur değeri yoktur.
2. Küçük dosya avantajı bağlantı kurma ve toplu dizinlemeden gelir: rsync daemon her turda yeniden listeleme yapıp dosya dosya müzakere ederken, msync tek bir oturumla tüm dizin ağacını çeker; 953 ms, yerel dizin dolaşımı ve 1000 `rename` işleminin alt sınırına yakındır.
3. 1 MiB'lik artış yalnızca 1.86 MB çevrimiçi bayt aktarır, `reused_bytes=132414144` CDC yeniden kullanımının etkin olduğunu gösterir; rsync yalnızca fark bloklarını aktarsa da 128 MiB üzerinde kayan doğrulama yapmak zorundadır ve 9.5 s'nin büyük kısmı yerel CPU'da harcanır. İlk turdaki 1574 ms, sonraki iki turdaki 1078 / 1048 ms'den yüksektir; bu, blok dizininin ilk kez yeniden oluşturulmasının maliyetidir, istikrarlı durumda sonraki iki tur dikkate alınmalıdır.

#### Tekrarlanabilirlik

```bash
# Çok ana bilgisayarlı yönlü matris（tek kurulum, başarısız bağlantılar atlanır ve kısmi sonuçlar korunur）
bun msync/bench/run_matrix.js

# Tek makine netns simülasyonu: 100 ms RTT, %1 paket kaybı, 4 port
BIN=/path/to/linux/msync bash msync/bench/netns_sim.sh 100 1
```

> Tamamlanmamış maddeler: c1→n1 için `s5_inc_mid` ile sea→n1 için `s2`–`s5` testleri, karşı taraf SSH zaman aşımı nedeniyle tamamlanamadı; n1→sea için rsync, 30 s zaman aşımının alt sınırıdır. Yukarıdaki eksiklikler, "msync'in ölçülebilir tüm senaryolarda rsync'ten daha yavaş olmadığı" sonucunu etkilememektedir.
