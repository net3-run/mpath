Dema testê: 2026-12-01; Apple M2 Max (12 çek, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Dema xerckirî ya modan

Yekeya di tabloyê de `ns/op` e, çiqas biçûktir ew qas baştir e.

| Moda      | Navîn |
| --------- | ---: |
| Highspeed |  83.1 |
| Smooth    |  54.5 |
| Balanced  |  45.2 |

### Rêbaza testê

Her moda pêşî bi 200 paket, 40 ms RTT û barê 1200 bayt germ dike heta rewşa aram, dûv re carekî ACK, carekî `decision` û carekî `on_sent_at` dipîve. Sê mod heman koma derxistinê bi hev re bikar tînin, da ku ji guherînên ji rewşa rê û rêza nimûneyan dûr be.

### Dubarekirin

```sh
cargo bench -p mpath-cc --bench cc_hotpath
```
