### Mahalliy boshidan oxirigacha taqqoslash

Sinov muhiti: Apple M2 Max (12 yadro, 64 GiB), macOS aarch64; parity `0x325c8c49406cb3d4`.

#### Oqim o'tkazish qobiliyati

Jadvaldagi birlik `MiB/s`, qiymat qancha katta bo'lsa, shuncha yaxshi. Nisbiy koeffitsiyent joriy amalga oshirishni mos me'yoriy amalga oshirishga bo'lish orqali hisoblanadi:

| Amalga oshirish  | stream | mpath ga nisbatan | tcp ga nisbatan | quinn ga nisbatan |
| ----- | -----: | ---------: | -------: | ---------: |
| mpath |  278.4 |       1.00 |     0.07 |       1.68 |
| tcp   | 3846.4 |      13.82 |     1.00 |      23.23 |
| quinn |  165.6 |       0.59 |     0.04 |       1.00 |

#### Ikki tomonlama kechikish

Jadvaldagi birlik `µs`, qiymat qancha kichik bo'lsa, shuncha yaxshi:

| Amalga oshirish  | P50 | P95 | mpath P50 ga nisbatan | mpath P95 ga nisbatan |
| ----- | --: | --: | -------------: | -------------: |
| mpath |  29 |  41 |           1.00 |           1.00 |
| tcp   |  20 |  29 |           0.69 |           0.71 |
| quinn |  40 |  54 |           1.38 |           1.32 |

Qayta takrorlash buyruqlari:

```sh
cargo bench -p mpath-hio --bench hio_compare -- --json
```

Dastlabki ma'lumotlar: [mpath-hio/bench/data/local.json](https://atomgit.com/net3/mpath/tree/main/mpath-hio/bench/data/local.json).

### Ichki issiq yo'l

Sinov vaqti: 2026-12-01; Apple M2 Max (12 yadro, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

#### Nol ko'chirish va sahifa to'plami

Jadvaldagi kechikish birligi `ns`, o'tkazish qobiliyati birligi `GiB/s`.

| Yo'l                    |   Kechikish |  O'tkazish qobiliyati |
| ----------------------- | -----: | ----: |
| GRO umumiy nol ko'chirish, 44 bo'lak    |  187.2 | 302.0 |
| GRO ko'chirish, 44 bo'lak          | 1590.4 |  35.6 |
| Sahifa to'plami seal/open, 1380 B   |  183.6 |   7.0 |
| Heap ko'chirish seal/open, 1380 B |  179.3 |   7.2 |

GRO o'tkazish qobiliyati bo'laklash yoki ko'chirish uchun ishlatilgan baytlar soniga ko'ra hisoblanadi va keyingi protokolni qayta ishlashni o'z ichiga olmaydi; sahifa to'plami va heap yo'llarining har biri bir marta to'liq seal/open amalini bajaradi.

#### Taymer g'ildiragi

Jadvaldagi umumiy sarflangan vaqt birligi `ns`, har bir sessiyaga to'g'ri keladigan vaqt sessiyalar soniga teng taqsimlanadi.

| Sessiyalar soni |    Umumiy vaqt | Har bir sessiya |
| ------ | --------: | -----: |
| 1      |      40.6 |   40.6 |
| 64     |     831.8 |   13.0 |
| 1024   |  12,930.3 |   12.6 |
| 10000  | 115,319.5 |   11.5 |

#### UDP va TCP

Jadvaldagi kechikish birligi `µs`, o'tkazish qobiliyati birligi `MiB/s`.

| Me'yoriy sinov                 |  Kechikish |  O'tkazish qobiliyati |
| -------------------- | ----: | ----: |
| UDP 64×1380 ommaviy yuborish va qabul qilish | 352.0 | 239.3 |
| TCP loopback ikki tomonlama 1380 B  |  37.2 |  70.8 |

#### Sinov usuli

GRO umumiy yo'li faqat 44 ta ortiqcha bo'lakni bo'laklaydi, ko'chirish yo'li esa shuncha baytni ko'chiradi; sahifa to'plami va heap yo'llarining har biri 1380 baytli bir marta seal/open amalini bajaradi. UDP me'yoriy sinovida har bir davrda 64 ta 1380 baytli datagramma yuboriladi va ularning barchasi qaytarib olinadi; TCP me'yoriy sinovida loopback ulanishida bir marta ikki tomonlama almashinuv bajariladi; taymer g'ildiragi esa 1, 64, 1024 va 10000 ta sessiyada bir marta upsert hamda muddati o'tganlarni skanerlashni bajaradi.

#### Qayta takrorlash

```sh
cargo bench -p mpath-hio --bench hio_hotpath
```
