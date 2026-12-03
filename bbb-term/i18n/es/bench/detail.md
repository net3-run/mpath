Fecha de evaluación: 2026-12-01; Apple M2 Max (12 núcleos, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Análisis de VT

La unidad de la tabla es `MiB/s`; cuanto mayor, mejor. La entrada es siempre un fotograma de una pantalla de 200×60.

| Carga                                       | Rendimiento |
| --------------------------- | -----: |
| SGR repetido                                |      1039.1 |
| ASCII puro                                  |       700.3 |
| ANSI/UTF-8 mixto                            |       673.0 |
| Desplazamiento continuo                     |       507.5 |
| CJK puro                                    |       315.8 |
| CJK mixto                                   |       206.3 |
| ANSI/UTF-8 mixto (con instantánea retenida) |       662.9 |

### Diferencias y renderizado

La unidad de la tabla es `µs`; cuanto menor, mejor.

| Operación                                                       | Media |
| ------------------------ | ----: |
| Codificación de diferencias                                     | 19.67 |
| Codificación de diferencias (escritura en un búfer reutilizado) | 19.90 |
| Ciclo completo de diferencias                                   | 51.40 |
| Decodificación de diferencias                                   | 30.39 |
| Renderizado ANSI                                                | 27.46 |
| Codificación de diferencias de una sola celda                   | 0.419 |
| Renderizado ANSI de una sola celda                              | 0.427 |
| Codificación de diferencias de desplazamiento                   | 1.383 |
| Renderizado ANSI de desplazamiento                              | 1.202 |

### Predicción y sincronización de estado

Las mediciones de predicción de la tabla se expresan en `ns`; el resto, en `µs`.

| Prueba                                                   | Media |
| ---------------------- | ----: |
| Predicción de pulsaciones de teclas                      |  44.2 |
| Codificación de diferencias con diccionario SSP          | 47.91 |
| Reensamblado en orden inverso de fragmentos SSP de 280 B | 88.01 |

### Metodología de evaluación

En el análisis de VT se introdujeron repetidamente fotogramas pregenerados de 200×60, que abarcaban ASCII puro, CJK, SGR y desplazamiento continuo; las diferencias y el renderizado se midieron por separado en pantallas completas y en modificaciones de una sola celda; la predicción midió la puesta en cola de una pulsación de tecla y el eco local; y en los fragmentos de SSP se midieron la compresión de 40 fotogramas y el reensamblado en orden inverso de 280 bytes.

### Reproducción

```sh
cargo bench -p bbb-term --bench term_hotpath
```
