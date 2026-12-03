Mérés dátuma: 2026-12-01; Apple M2 Max (12 mag, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Működési módok időigénye

A táblázat mértékegysége `ns/op`, minél kisebb, annál jobb.

| Mód       | Átlag |
| --------- | ---: |
| Highspeed |  83.1 |
| Smooth    |  54.5 |
| Balanced  |  45.2 |

### Mérési módszertan

Minden módot először 200 csomaggal, 40 ms RTT-tel és 1200 byte-os terheléssel bemelegítenek állapotos üzemig, majd mérnek egy ACK-t, egy `decision`-t és egy `on_sent_at`-t. A három mód ugyanazon bemeneti adathalmazt használja, elkerülendő az útvonal-állapotból és a minta-sorrendből eredő torzítást.

### Reprodukálás

```sh
cargo bench -p mpath-cc --bench cc_hotpath
```
