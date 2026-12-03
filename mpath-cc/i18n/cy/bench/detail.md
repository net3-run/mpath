Amser prawf: 2026-12-01; Apple M2 Max (12 cyfernod, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Amser y moddau

Unedau'r tabl `ns/op`; maint llai yw well.

| Modd      | Cyfartaledd |
| --------- | ---: |
| Highspeed |        83.1 |
| Smooth    |        54.5 |
| Balanced  |        45.2 |

### Dull prawf

Rhoddir gwres i bob modd i gyflwr sefydlog gyda 200 pecyn, RTT 40 ms, llwyth 1200 beit cyn mesur un ACK, un `decision` ac un `on_sent_at`. Mae'r tri modd yn rhannu'r un set mewnbwn, gan osgoi gwall a ddaw o gyflwr llwybr a drefn samplau.

### Ailadroddiant

```sh
cargo bench -p mpath-cc --bench cc_hotpath
```
