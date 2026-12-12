### Comparación de extremo a extremo en local

Entorno de evaluación: Apple M2 Max (12 núcleos, 64 GiB), macOS aarch64; paridad `0x325c8c49406cb3d4`.

#### Rendimiento de flujo

Unidad en la tabla: `MiB/s`; cuanto mayor, mejor. El factor relativo es la implementación actual dividida por la implementación de referencia correspondiente:

| Implementación  | stream | Relativo a mpath | Relativo a tcp | Relativo a quinn |
| ----- | -----: | ---------: | -------: | ---------: |
| mpath |  278.4 |       1.00 |     0.07 |       1.68 |
| tcp   | 3846.4 |      13.82 |     1.00 |      23.23 |
| quinn |  165.6 |       0.59 |     0.04 |       1.00 |

#### Latencia de ida y vuelta

Unidad en la tabla: `µs`; cuanto menor, mejor:

| Implementación  | P50 | P95 | Relativo a mpath P50 | Relativo a mpath P95 |
| ----- | --: | --: | -------------: | -------------: |
| mpath |  29 |  41 |           1.00 |           1.00 |
| tcp   |  20 |  29 |           0.69 |           0.71 |
| quinn |  40 |  54 |           1.38 |           1.32 |

Comando de reproducción:

```sh
cargo bench -p mpath-hio --bench hio_compare -- --json
```

Datos originales: [mpath-hio/bench/data/local.json](https://atomgit.com/net3/mpath/tree/main/mpath-hio/bench/data/local.json).

### Ruta interna en caliente

Fecha de evaluación: 2026-12-01; Apple M2 Max (12 núcleos, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

#### Cero copia y grupo de páginas

Unidad de latencia en la tabla: `ns`; unidad de rendimiento: `GiB/s`.

| Ruta                    |   Latencia |  Rendimiento |
| ----------------------- | -----: | ----: |
| GRO compartido cero copia, 44 segmentos    |  187.2 | 302.0 |
| GRO copia, 44 segmentos          | 1590.4 |  35.6 |
| Grupo de páginas seal/open, 1380 B   |  183.6 |   7.0 |
| Copia en heap seal/open, 1380 B |  179.3 |   7.2 |

El rendimiento de GRO se calcula según los bytes rebanados o copiados, sin incluir el procesamiento posterior del protocolo; tanto el grupo de páginas como la ruta del heap incluyen un seal/open completo.

#### Ronda de temporización

Unidad del tiempo total en la tabla: `ns`; el tiempo por sesión se promedia entre el número de sesiones.

| Número de sesiones |    Tiempo total | Por sesión |
| ------ | --------: | -----: |
| 1      |      40.6 |   40.6 |
| 64     |     831.8 |   13.0 |
| 1024   |  12,930.3 |   12.6 |
| 10000  | 115,319.5 |   11.5 |

#### UDP y TCP

Unidad de latencia en la tabla: `µs`; unidad de rendimiento: `MiB/s`.

| Referencia                 |  Latencia |  Rendimiento |
| -------------------- | ----: | ----: |
| UDP, envío y recepción por lotes, 64×1380 | 352.0 | 239.3 |
| TCP, ida y vuelta en bucle, 1380 B  |  37.2 |  70.8 |

#### Método de evaluación

La ruta compartida de GRO solo rebanó paquetes de más de 44 segmentos; la ruta de copia copió la misma cantidad de bytes. Tanto el grupo de páginas como la ruta del heap completaron un seal/open de 1380 bytes. En la referencia UDP, cada ronda envía 64 datagramas de 1380 bytes y los recibe todos; en la referencia TCP, se completa una ida y vuelta en la conexión de bucle; la ronda de temporización ejecuta un upsert y un escaneo de expiración una vez con 1, 64, 1024 y 10000 sesiones.

#### Reproducción

```sh
cargo bench -p mpath-hio --bench hio_hotpath
```
