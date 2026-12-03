Fecha de evaluación: 2026-12-01; Apple M2 Max (12 núcleos, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Latencia del plano de datos

Unidad en la tabla: `ns`; a menor, mejor. 1k de paquetes en bucle se promedian por paquete.

| Referencia                                     |       Media |
| ------------------------ | ----------: |
| Codif./decodif. de cabeceras de trama de datos |        60.8 |
| Codif./decodif. de tramas ACK                  |       104.0 |
| 1k de paquetes en bucle, tx/rx (por paquete)   |     1,067.6 |
| Reensamblaje desordenado de 4 vías, 1 MiB      |   139,725.3 |
| Recuperación SACK, 4 rutas, 5% de pérdida      | 1,610,945.6 |

### Throughput del plano de datos

Unidad en la tabla: `GiB/s`; a mayor, mejor.

| Referencia                                     | Throughput |
| ------------------------ | ----: |
| Codif./decodif. de cabeceras de trama de datos |      19.93 |
| Reensamblaje desordenado de 4 vías, 1 MiB      |       6.99 |
| Recuperación SACK, 4 rutas, 5% de pérdida      |       0.75 |

1k de paquetes en bucle: 0.94 Mpps.

### Método de evaluación

Cada referencia se precalienta de forma independiente durante 3 s y luego se recogen 100 muestras para calcular la media. La codificación/descodificación de cabeceras y tramas ACK utiliza una carga de 1300 bytes; la recuperación de 4 vías fija un 5% de pérdida y un total de 1,3 MB; el reensamblaje desordenado usa un mensaje de 1 MiB con cada bloque llegando en desorden.

### Reproducción

```sh
cargo bench -p mpath-core --bench core_hotpath
```
