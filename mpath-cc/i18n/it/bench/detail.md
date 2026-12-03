Data di valutazione: 2026-12-01; Apple M2 Max (12 core, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Durata delle modalità

L'unità nella tabella è `ns/op`; valori più bassi sono preferibili.

| Modalità  | Media |
| --------- | ---: |
| Highspeed |  83.1 |
| Smooth    |  54.5 |
| Balanced  |  45.2 |

### Metodo di valutazione

Ogni modalità viene prima riscaldata con 200 pacchetti, RTT di 40 ms e payload di 1200 byte fino al regime stazionario, quindi si misura un ACK, una `decision` e un `on_sent_at`. Le tre modalità condividono lo stesso insieme di input per evitare deviazioni dovute allo stato del percorso e all'ordine dei campioni.

### Riproduzione

```sh
cargo bench -p mpath-cc --bench cc_hotpath
```
