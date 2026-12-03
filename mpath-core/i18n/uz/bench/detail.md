Baholash sanasi: 2026-12-01; Apple M2 Max (12 yadro, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Data qatlami kechikishi

Jadvaldagi birlik `ns`; qancha kichik bo'lsa, shuncha yaxshi; 1k paket halqa qaytarish qiymati har bir paketga teng taqsimlanadi.

| Me'yor                                         | O'rtacha qiymat |
| ------------------------ | ----------: |
| Kadr sarlavhasi kodlash/dekodlash              |            60.8 |
| ACK kadr kodlash/dekodlash                     |           104.0 |
| 1k paket halqa qaytarish (har bir paket uchun) |         1,067.6 |
| 1 MiB to'rt kanal tartibsiz yig'ish            |       139,725.3 |
| 4 yo'lak 5% paket yo'qotish SACK tiklash       |     1,610,945.6 |

### Data qatlami uzatish tezligi

Jadvaldagi birlik `GiB/s`; qancha katta bo'lsa, shuncha yaxshi.

| Me'yor                                   | Uzatish tezligi |
| ------------------------ | ----: |
| Kadr sarlavhasi kodlash/dekodlash        |           19.93 |
| 1 MiB to'rt kanal tartibsiz yig'ish      |            6.99 |
| 4 yo'lak 5% paket yo'qotish SACK tiklash |            0.75 |

1k paket halqa qaytarish 0.94 Mpps.

### Baholash usuli

Har bir me'yor alohida 3 soniya oldindan isitiladi, keyin 100 ta namuna yig'ilib o'rtacha qiymat olinadi. Kadr sarlavhasi va ACK kodlash/dekodlash uchun 1300 bayt yuklama ishlatiladi; to'rt yo'lak tiklashda 5% paket yo'qotish va 1.3 MB umumiy hajm o'zgarmas holda belgilanadi; tartibsiz yig'ishda 1 MiB xabar ishlatiladi, har bir blok tartibsiz keladi.

### Takrorlash

```sh
cargo bench -p mpath-core --bench core_hotpath
```
