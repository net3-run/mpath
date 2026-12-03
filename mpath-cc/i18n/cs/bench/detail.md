Doba měření: 2026-12-01; Apple M2 Max (12 jader, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Doba režimů

Jednotka v tabulce `ns/op`, nižší hodnota je lepší.

| Režim     | Průměr |
| --------- | ---: |
| Highspeed |   83.1 |
| Smooth    |   54.5 |
| Balanced  |   45.2 |

### Metoda měření

Každý režim se nejdřív ohřeje do ustáleného stavu pomocí 200 paketů, RTT 40 ms a payloadu 1200 bajtů, poté se změří jednou ACK, jednou `decision` a jednou `on_sent_at`. Všechny tři režimy sdílejí stejnou sadu vstupů, aby se eliminovala odchylka způsobená stavem cesty a pořadím vzorků.

### Reprodukcce

```sh
cargo bench -p mpath-cc --bench cc_hotpath
```
