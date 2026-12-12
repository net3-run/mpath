### Yerli qurğuda ucdan uca müqayisə

Qiymətləndirmə mühiti: Apple M2 Max (12 nüvə, 64 GiB), macOS aarch64; paritet `0x325c8c49406cb3d4`.

#### Axın ötürmə qabiliyyəti

Cədvəldə vahid `MiB/s`-dir, göstərici nə qədər böyükdürsə, bir o qədər yaxşıdır. Nisbi əmsal cari tətbiqin müvafiq etalon tətbiqə bölünməsi ilə hesablanır:

| Tətbiq  | stream | mpath-ə nisbət | tcp-yə nisbət | quinn-ə nisbət |
| ----- | -----: | ---------: | -------: | ---------: |
| mpath |  278.4 |       1.00 |     0.07 |       1.68 |
| tcp   | 3846.4 |      13.82 |     1.00 |      23.23 |
| quinn |  165.6 |       0.59 |     0.04 |       1.00 |

#### Gediş-gəliş gecikməsi

Cədvəldə vahid `µs`-dir, göstərici nə qədər kiçikdirsə, bir o qədər yaxşıdır:

| Tətbiq  | P50 | P95 | mpath P50-ə nisbət | mpath P95-ə nisbət |
| ----- | --: | --: | -------------: | -------------: |
| mpath |  29 |  41 |           1.00 |           1.00 |
| tcp   |  20 |  29 |           0.69 |           0.71 |
| quinn |  40 |  54 |           1.38 |           1.32 |

Təkrar istehsal əmri:

```sh
cargo bench -p mpath-hio --bench hio_compare -- --json
```

İlkin məlumatlar: [mpath-hio/bench/data/local.json](https://atomgit.com/net3/mpath/tree/main/mpath-hio/bench/data/local.json).

### Daxili isti yol

Qiymətləndirmə vaxtı: 2026-12-01; Apple M2 Max (12 nüvə, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

#### Sıfır köçürmə və səhifə ehtiyatı

Cədvəldə gecikmənin vahidi `ns`, ötürmə qabiliyyətinin vahidi isə `GiB/s`-dir.

| Yol                    |   gecikmə |  ötürmə qabiliyyəti |
| ----------------------- | -----: | ----: |
| GRO paylaşılan sıfır köçürmə, 44 seqment    |  187.2 | 302.0 |
| GRO köçürmə, 44 seqment          | 1590.4 |  35.6 |
| Səhifə ehtiyatı seal/open, 1380 B   |  183.6 |   7.0 |
| Yığın köçürməsi seal/open, 1380 B |  179.3 |   7.2 |

GRO-nun ötürmə qabiliyyəti dilimləmə və ya köçürmə zamanı emal olunan bayt sayına görə hesablanır və sonrakı protokol emalını əhatə etmir; səhifə ehtiyatı və yığın yollarının hər biri bir tam seal/open əməliyyatını əhatə edir.

#### Zamanlama çarxı

Cədvəldə ümumi xərclənmiş vaxtın vahidi `ns`-dir, hər sessiyanın xərclədiyi vaxt sessiya sayına görə bərabər bölünür.

| Sessiya sayı |    ümumi xərclənmiş vaxt | hər sessiya |
| ------ | --------: | -----: |
| 1      |      40.6 |   40.6 |
| 64     |     831.8 |   13.0 |
| 1024   |  12,930.3 |   12.6 |
| 10000  | 115,319.5 |   11.5 |

#### UDP və TCP

Cədvəldə gecikmənin vahidi `µs`, ötürmə qabiliyyətinin vahidi isə `MiB/s`-dir.

| Etalon                 |  gecikmə |  ötürmə qabiliyyəti |
| -------------------- | ----: | ----: |
| UDP 64×1380 toplu göndərmə və qəbul | 352.0 | 239.3 |
| TCP qayıdış gediş-gəlişi, 1380 B  |  37.2 |  70.8 |

#### Qiymətləndirmə üsulu

GRO paylaşılan yolu yalnız 44 seqmentli superpaketləri dilimləyir, köçürmə yolu isə eyni miqdarda baytı köçürür; səhifə ehtiyatı və yığın yollarının hər biri 1380 baytlıq bir seal/open əməliyyatını tamamlayır. UDP etalonu hər dövrdə 64 ədəd 1380 baytlıq datagramma göndərir və hamısını qaytarır; TCP etalonu qayıdış bağlantısında bir gediş-gəliş tamamlayır; zamanlama çarxı 1, 64, 1024 və 10000 sessiya sayında bir dəfə upsert və müddəti keçmişlərin skanını həyata keçirir.

#### Təkrar istehsal

```sh
cargo bench -p mpath-hio --bench hio_hotpath
```
