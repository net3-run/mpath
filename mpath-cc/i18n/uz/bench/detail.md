Baholash vaqti: 2026-12-01; Apple M2 Max (12 yadro, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Rejim vaqti

Jadval birligi `ns/op`; qancha kichik bo'lsa, shuncha yaxshi.

| Rejim     | O'rtacha |
| --------- | ---: |
| Highspeed |     83.1 |
| Smooth    |     54.5 |
| Balanced  |     45.2 |

### Baholash usuli

Har bir rejim avval 200 ta paket, 40 ms RTT va 1200 bayt yuk bilan barqaror holatgacha isitiladi, so'ng bitta ACK, bitta `decision` va bitta `on_sent_at` o'lchanadi. Uch rejim ham bir xil kirish ma'lumotlaridan foydalanadi, shu bilan yo'l holati va namuna tartibidan kelib chiqadigan og'ishlardan saqlaniladi.

### Takrorlash

```sh
cargo bench -p mpath-cc --bench cc_hotpath
```
