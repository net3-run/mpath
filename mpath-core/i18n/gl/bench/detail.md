Data da avaliación: 2026-12-01; Apple M2 Max (12 núcleos, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Latencia do plano de datos

A unidade das táboas é `ns`, canto menor, mellor; o bucle de retorno de 1k paquetes amortízase por paquete.

| Proba de referencia                                                |       Media |
| ------------------------ | ----------: |
| Codificación e descodificación de cabeceiras de tramas de datos    |        60.8 |
| Codificación e descodificación de tramas ACK                       |       104.0 |
| Envío e recepción en bucle de retorno de 1k paquetes (por paquete) |     1,067.6 |
| Reensamblaxe desordenada de 1 MiB con catro rutas                  |   139,725.3 |
| Recuperación SACK con 4 rutas e un 5% de perda de paquetes         | 1,610,945.6 |

### Rendemento do plano de datos

A unidade das táboas é `GiB/s`, canto maior, mellor.

| Proba de referencia                                             | Rendemento |
| ------------------------ | ----: |
| Codificación e descodificación de cabeceiras de tramas de datos |      19.93 |
| Reensamblaxe desordenada de 1 MiB con catro rutas               |       6.99 |
| Recuperación SACK con 4 rutas e un 5% de perda de paquetes      |       0.75 |

O bucle de retorno de 1k paquetes alcanza 0,94 Mpps.

### Metodoloxía de avaliación

Cada proba de referencia quéntase de forma independente durante 3 segundos e despois recóllense 100 mostras para calcular a media. A codificación e descodificación de cabeceiras de trama e de ACK emprega cargas útiles de 1300 bytes; a recuperación en catro rutas fixa unha perda de paquetes do 5% e un volume total de 1,3 MB; a reensamblaxe desordenada usa mensaxes de 1 MiB, cos bloques chegando fóra de orde.

### Reprodución

```sh
cargo bench -p mpath-core --bench core_hotpath
```
