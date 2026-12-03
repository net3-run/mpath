Ùine dearbaidh: 2026-12-01; Apple M2 Max (12 niùclais, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`。

### Ùine nan modh

Is e `ns/op` a tha nan aonadan sa phlàna, is fheàrr 's a bhith nas lugha。

| Modh      | Cuibheas |
| --------- | ---: |
| Highspeed |     83.1 |
| Smooth    |     54.5 |
| Balanced  |     45.2 |

### Dòigh dearbaidh

Tha gach modh a' teasachadh gu staid chunbhalach le 200 phacaid, 40 ms RTT, agus carg 1200 bayt, an uair sin a' tomhas aon ACK, aon `decision` agus aon `on_sent_at`. Tha nan trì modhan a' co-roinn an aon sheata de shoidhnichean, gus caochlaidhean bho staid slighe agus òrdugh nam samplaichean a sheachnadh。

### Ath-dhèanamh

```sh
cargo bench -p mpath-cc --bench cc_hotpath
```
