Mælitími: 2026-12-01; Apple M2 Max (12 kjarna, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Tími fyrir hvern ham

Einingin í töflunni er `ns/op`; minna er betra.

| Ham       | Meðalgildi |
| --------- | ---: |
| Highspeed |       83.1 |
| Smooth    |       54.5 |
| Balanced  |       45.2 |

### Mæliaðferð

Hverjum ham er fyrst hlaðin 200 pökkum, 40 ms RTT og 1200 bíta álagi til að ná jafnvægisstöðu, mæld er síðan ein ACK, ein `decision` og ein `on_sent_at`. Allir þrír harnir deila sömu inntaki til að forðast hliðskömmu vegna slóðarstöðu og sýnisraða.

### Endurgerð

```sh
cargo bench -p mpath-cc --bench cc_hotpath
```
