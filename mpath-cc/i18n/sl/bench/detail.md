Čas ocenitve: 2026-12-01; Apple M2 Max (12 jedrov, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Čas izvajanja po načinih

Enote v tabeli so `ns/op`; manjša je boljša.

| Način     | Povprečje |
| --------- | ---: |
| Highspeed |      83.1 |
| Smooth    |      54.5 |
| Balanced  |      45.2 |

### Postopek ocenitve

Vsak način najprej segreje do ustaljenega stanja s 200 paketi, RTT 40 ms in naložo 1200 B, nato pa se izmeri po en ACK, en `decision` in en `on_sent_at`. Vsi trije načini uporabljajo isti niz vnosov, da se izognejo popačenju zaradi stanja poti in vrstnega reda vzorcev.

### Reprodukcija

```sh
cargo bench -p mpath-cc --bench cc_hotpath
```
