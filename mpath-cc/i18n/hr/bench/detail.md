Vrijeme evaluacije：2026-12-01；Apple M2 Max（12 jezgri，64 GiB），macOS arm64，`rustc 1.102.0-nightly`。

### Trajanje po načinu rada

Jedinica u tablici `ns/op`，manja je bolja。

| Način rada | Prosjek |
| --------- | ---: |
| Highspeed  |    83.1 |
| Smooth     |    54.5 |
| Balanced   |    45.2 |

### Metoda evaluacije

Svaki se način rada prvo zagrijeva do stabilnog stanja s 200 paketa，RTT 40 ms i opterećenjem 1200 bajtova，zatim se izmjeri jedan ACK，jedan `decision` i jedan `on_sent_at`。Sva tri načina rada koriste isti skup ulaznih podataka，izbjegavajući pristranost uzrokovanu stanjem putanje i redoslijedom uzoraka。

### Reprodukcija

```sh
cargo bench -p mpath-cc --bench cc_hotpath
```
