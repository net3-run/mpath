Data de avaliación: 2026-12-01; Apple M2 Max (12 núcleos, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Tempo por modo

A unidade na táboa é `ns/op`; canto menor, mellor.

| Modo      | Media |
| --------- | ---: |
| Highspeed |  83.1 |
| Smooth    |  54.5 |
| Balanced  |  45.2 |

### Método de avaliación

Cada modo escálana primeiro ata o estado estacionario con 200 paquetes, RTT de 40 ms e carga de 1200 bytes, e despois mide unha vez ACK, unha vez `decision` e unha vez `on_sent_at`. Os tres modos comparten o mesmo conxunto de entradas para evitar sesgos derivados do estado da ruta e da orde das mostras.

### Reprodución

```sh
cargo bench -p mpath-cc --bench cc_hotpath
```
