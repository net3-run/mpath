Testdatum: 2026-12-01; Apple M2 Max (12 kärnor, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Tidsåtgång per läge

Enheten i tabellen är `ns/op`; lägre värde är bättre.

| Läge      | Medelvärde |
| --------- | ---: |
| Highspeed |       83.1 |
| Smooth    |       54.5 |
| Balanced  |       45.2 |

### Testmetod

Varje läge värms först upp med 200 paket, 40 ms RTT och 1200 byte last till steady state, varefter ett ACK, ett `decision` och ett `on_sent_at` mäts. De tre lägena delar samma indata för att undvika avvikelser orsakade av ruttillstånd och provsekvens.

### Återproduktion

```sh
cargo bench -p mpath-cc --bench cc_hotpath
```
