Evaluering udført: 2026-12-01; Apple M2 Max (12 kerne, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Runtime pr. tilstand

Enheden i tabellen er `ns/op` — lavere er bedre.

| Tilstand  | Gennemsnit |
| --------- | ---: |
| Highspeed |       83.1 |
| Smooth    |       54.5 |
| Balanced  |       45.2 |

### Metode

Hver tilstand opvarmes først til en stabil tilstand med 200 pakker, 40 ms RTT og 1200 bytes belastning, hvorefter én ACK, én `decision` og én `on_sent_at` måles. Alle tre tilstande bruger den samme inputgruppe for at undgå bias fra tilstandsvarieringer og sample-rækkefølge.

### Reproduktion

```sh
cargo bench -p mpath-cc --bench cc_hotpath
```
