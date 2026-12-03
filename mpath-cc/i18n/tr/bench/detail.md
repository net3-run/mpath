Değerlendirme zamanı：2026-12-01；Apple M2 Max（12 çekirdek，64 GiB），macOS arm64，`rustc 1.102.0-nightly`。

### Mod Süreleri

Tablodaki birim `ns/op`'tür; ne kadar düşükse o kadar iyi.

| Mod       | Ortalama |
| --------- | ---: |
| Highspeed |     83.1 |
| Smooth    |     54.5 |
| Balanced  |     45.2 |

### Değerlendirme Yöntemi

Her mod önce 200 paket, 40 ms RTT ve 1200 bayt yük ile kararlı duruma ısıtılır, ardından bir ACK, bir `decision` ve bir `on_sent_at` ölçümü alınır. Üç mod aynı giriş setini paylaşarak yol durumu ve örnek sıralamasından kaynaklanan sapmalar önlenir.

### Yeniden Üretim

```sh
cargo bench -p mpath-cc --bench cc_hotpath
```
