Baholash vaqti: 2026-12-01; Apple M2 Max (12 yadro, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### VT tahlili

Jadvaldagi birlik `MiB/s`, qanchalik katta boʻlsa shunchalik yaxshi; kirishlar 200×60 ekranning bitta kadridan iborat.

| Yuklama                                         | Oʻtkazuvchanlik |
| --------------------------- | -----: |
| Takroriy SGR                                    |          1039.1 |
| Sof ASCII                                       |           700.3 |
| Aralash ANSI/UTF-8                              |           673.0 |
| Aylantirib ekranni toʻldirish                   |           507.5 |
| Sof CJK                                         |           315.8 |
| CJK aralash                                     |           206.3 |
| Aralash ANSI/UTF-8 (snapshot saqlanib turilgan) |           662.9 |

### Farq va renderlash

Jadvaldagi birlik `µs`, qanchalik kichik boʻlsa shunchalik yaxshi.

| Amal                                               | Oʻrtacha |
| ------------------------ | ----: |
| Farq kodlash                                       |    19.67 |
| Farq kodlash (qayta ishlatiladigan buferga yozish) |    19.90 |
| Farq aylanmasi                                     |    51.40 |
| Farq dekodlash                                     |    30.39 |
| ANSI renderlash                                    |    27.46 |
| Bitta katak uchun farq kodlash                     |    0.419 |
| Bitta katak uchun ANSI renderlash                  |    0.427 |
| Aylantirishda farq kodlash                         |    1.383 |
| Aylantirishda ANSI renderlash                      |    1.202 |

### Bashoratlash va holat sinxronizatsiyasi

Jadvalda bashorat birligi `ns`, qolgan birliklar `µs`.

| Benchmark                                             | Oʻrtacha |
| ---------------------- | ----: |
| Tugma bosishini bashoratlash                          |     44.2 |
| SSP lugʻati farqini kodlash                           |    47.91 |
| SSP boʻlaklarini teskari tartibda qayta yigʻish 280 B |    88.01 |

### Baholash usuli

VT tahlilida oldindan yaratilgan 200×60 kadrlar qayta-qayta kiritildi; sof ASCII, CJK, SGR va aylantirib ekranni toʻldirish qamrab olindi; farq va renderlash toʻliq ekran hamda bitta katakni qayta yozishda alohida oʻlchandi; bashoratlash bitta tugma bosishini navbatga qoʻyish va mahalliy aks sado bilan oʻlchandi; SSP boʻlaklari boʻyicha 40 kadrni siqish va 280 baytni teskari tartibda qayta yigʻish oʻlchandi.

### Qayta ishlab chiqarish

```sh
cargo bench -p bbb-term --bench term_hotpath
```
