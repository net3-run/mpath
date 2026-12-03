Hindamise kuupäev: 2026-12-01; Apple M2 Max (12 tuuma, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Kulunud aeg režiimide järgi

Tabelis on ühikud `ns/op` – mida väiksem, seda parem.

| Režiim    | Keskmine |
| --------- | ---: |
| Highspeed |     83.1 |
| Smooth    |     54.5 |
| Balanced  |     45.2 |

### Hindamise meetod

Iga režiim soojendub esmalt püsiolekusse 200 paketiga, 40 ms RTT ja 1200-baidsi andmevooga, seejärel mõõdetakse üks ACK, üks `decision` ja üks `on_sent_at`. Kolm režiimi jagavad ühiseid sisendeid, et vältida teeoleku ja proovide järjekorra tingitud viga.

### Kordamine

```sh
cargo bench -p mpath-cc --bench cc_hotpath
```
