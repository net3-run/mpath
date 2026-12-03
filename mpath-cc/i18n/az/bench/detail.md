Qiymətləndirmə tarixi: 2026-12-01; Apple M2 Max (12 nüvə, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Rejim müddəti

Cədvəldəki vahid `ns/op`-dur, kiçik olarsa bir o qədər yaxşıdır.

| Rejim     | Orta qiymət |
| --------- | ---: |
| Highspeed |        83.1 |
| Smooth    |        54.5 |
| Balanced  |        45.2 |

### Qiymətləndirmə üsulu

Hər rejimdə əvvəlcə 200 paket, 40 ms RTT və 1200 bayt yük ilə sabit vəziyyətə qədər qızdırma aparılır, sonra bir ACK, bir `decision` və bir `on_sent_at` ölçülür. Üç rejim eyni giriş dəstindən istifadə edir, yol vəziyyəti və nümunə ardıcıllığından qaynaqlanan sapmaları aradan qaldırmaq məqsədi ilə.

### Təkrarlama

```sh
cargo bench -p mpath-cc --bench cc_hotpath
```
