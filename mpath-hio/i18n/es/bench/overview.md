Pruebas locales de bucle (3 implementaciones × 2 escenarios): mpath supera a QUIC en un factor global de aproximadamente 1,5 (rendimiento de flujo 1,68 veces, P50 RTT 1,38 veces); frente a TCP, el rendimiento de flujo es de 0,07 veces y el P50 RTT es de 1,45 veces.

![Comparación del rendimiento de flujo y RTT extremo a extremo de mpath-hio con productos de la competencia](https://x-0.kdns.fr/y1QNoZmdA-MNGNat_CK9AHWiWcabbgpnSNzuT3tMEcM)

## Comparación con productos de la competencia

### Rendimiento de flujo

La unidad en la tabla es `MiB/s`; a mayor valor, mejor:

| Implementación  | Rendimiento de flujo | Relativo a mpath | Relativo a QUIC |
| ----- | -----: | ---------: | --------: |
| mpath |  278.4 |       1.00 |      1.68 |
| tcp   | 3846.4 |      13.82 |     23.23 |
| quinn |  165.6 |       0.59 |      1.00 |

### Latencia de ida y vuelta

La unidad en la tabla es `µs`; a menor valor, mejor. El formato relativo a QUIC/TCP es `relación P50 / relación P95`:

| Implementación  | P50 | P95 | Relativo a QUIC (P50/P95) | Relativo a TCP (P50/P95) |
| ----- | --: | --: | ------------------: | -----------------: |
| mpath |  29 |  41 |         0.73 / 0.76 |        1.45 / 1.41 |
| tcp   |  20 |  29 |         0.50 / 0.54 |        1.00 / 1.00 |
| quinn |  40 |  54 |         1.00 / 1.00 |        2.00 / 1.86 |

## Ruta interna en caliente

Microbenchmark local con Criterion (Apple M2 Max (12 núcleos, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Rutas en caliente de copia cero y de búfer de páginas:

![Tiempo de las rutas en caliente de copia cero y de búfer de memoria de mpath-hio](https://x-0.kdns.fr/wMvU8or4ymoq3KBAC71TJjXrJBoCZXE87vsyIlL9Vn0)

La unidad en la tabla es `ns/op`; a menor valor, mejor:

| Ruta                    |   Media |
| ----------------------- | -----: |
| Copia cero compartida GRO, 44 segmentos    |  187,2 |
| Copia GRO, 44 segmentos          | 1590,4 |
| seal/open del búfer de páginas, 1380 B   |  183,6 |
| seal/open de copia en heap, 1380 B |  179,3 |

Envío y recepción por lotes UDP 64×1380 en 352,0 µs (239,3 MiB/s); RTT de bucle TCP en 37,2 µs; cada sesión del temporizador consume de 11,5 a 40,6 ns.

Para el desglose completo, véase «Detalles de la evaluación de rendimiento» al final del documento.
