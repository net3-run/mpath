Måledato: 2026-12-01; Apple M2 Max (12 kjerner, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Tid per modus

Enhet i tabellen: `ns/op`; lavere er bedre.

| Modus     | Gjennomsnitt |
| --------- | ---: |
| Highspeed |         83.1 |
| Smooth    |         54.5 |
| Balanced  |         45.2 |

### Målemetode

Hver modus varmes først opp med 200 pakker, 40 ms RTT og 1200 byte last til stabil tilstand, deretter måles én ACK, én `decision` og én `on_sent_at`. De tre modusene bruker samme inngangsdata for å unngå skjevhet fra stietat og prøvesekvens.

### Reproduksjon

```sh
cargo bench -p mpath-cc --bench cc_hotpath
```
