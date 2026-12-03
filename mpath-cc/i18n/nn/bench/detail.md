Testdato: 2026-12-01; Apple M2 Max (12 kjernar, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Tid per modus

Eining i tabellen er `ns/op`, jo lågare, desto betre.

| Modus     | Gjomsnitt |
| --------- | ---: |
| Highspeed |      83.1 |
| Smooth    |      54.5 |
| Balanced  |      45.2 |

### Testmetode

Kvar modus blir først oppvarma til stabil tilstand med 200 pakkar, 40 ms RTT og 1200 byte last. Deretter måler vi éin ACK, éin `decision` og éin `on_sent_at`. Dei tre modusane deler den same inndata for å unngå avvik frå rutetilstand og prøverekkjefølgje.

### Reproduksjon

```sh
cargo bench -p mpath-cc --bench cc_hotpath
```
