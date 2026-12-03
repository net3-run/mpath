Fecha de la evaluación: 2026-12-01; Apple M2 Max (12 núcleos, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Tiempos por modo

La unidad de la tabla es `ns/op`; cuanto menor, mejor.

| Modo      | Media |
| --------- | ---: |
| Highspeed |  83.1 |
| Smooth    |  54.5 |
| Balanced  |  45.2 |

### Metodología de evaluación

Cada modo se precalienta primero hasta alcanzar un estado estable con 200 paquetes, un RTT de 40 ms y una carga útil de 1200 bytes, y después se mide una vez ACK, una vez `decision` y una vez `on_sent_at`. Los tres modos comparten el mismo conjunto de entradas para evitar sesgos causados por el estado de la ruta y el orden de las muestras.

### Reproducción

```sh
cargo bench -p mpath-cc --bench cc_hotpath
```
