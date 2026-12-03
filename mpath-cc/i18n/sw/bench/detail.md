Tarehe ya ukaguzi: 2026-12-01; Apple M2 Max (nuke 12, GiB 64), macOS arm64, `rustc 1.102.0-nightly`.

### Muda wa Mienzi

Uniti kwenye jedwali `ns/op`, ndogo ni bora.

| Hali      | Wastani |
| --------- | ---: |
| Highspeed |    83.1 |
| Smooth    |    54.5 |
| Balanced  |    45.2 |

### Mbinu ya Ukaguzi

Kila hali kwanza hutumia paketi 200, RTT ya 40 ms, na mzigo wa baiti 1200 ili kufikia hali ya usawa, kisha kupima ACK mmoja, `decision` mmoja na `on_sent_at` mmoja. Mienzi mitatu hushirika kundi lilo sawa la ingizo, ili kuepuka mkengele unaotokana na hali ya njia na mpangilio wa sampuli.

### Kurejea

```sh
cargo bench -p mpath-cc --bench cc_hotpath
```
