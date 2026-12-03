Dátum benchmarku：2026-12-01；Apple M2 Max（12 jadier，64 GiB），macOS arm64，`rustc 1.102.0-nightly`。

### Trvanie režimov

Jednotka v tabuľke je `ns/op`, menšia hodnota je lepšia.

| Režim     | Priemer |
| --------- | ---: |
| Highspeed |    83.1 |
| Smooth    |    54.5 |
| Balanced  |    45.2 |

### Metóda benchmarku

Každý režim sa najprv oteplí do ustáleneho stavu s 200 paketmi, RTT 40 ms a payloadom 1200 bajtov, potom sa zmeria jedna ACK, jedno `decision` a jedno `on_sent_at`. Všetky tri režimy zdieľajú rovnaký vstup s cieľom vyhnúť sa odchýkam spôsobeným stavom cesty a poradím vzoriek.

### Reprodukovanie

```sh
cargo bench -p mpath-cc --bench cc_hotpath
```
