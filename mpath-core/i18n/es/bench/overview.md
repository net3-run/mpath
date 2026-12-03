Microbenchmark de Criterion en máquina única (Apple M2 Max (12 núcleos, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Rendimiento del plano de datos:

![Rendimiento de la ruta caliente del plano de datos de mpath-core](https://x-0.kdns.fr/G-rgqcejc-5XKwTs5fJg4t6G2HHV-ksXrOOA3lrN8fU)

Unidades en la tabla: `GiB/s`; a mayor valor, mejor:

| Carga de trabajo                                           | Rendimiento |
| ------------------------ | ----: |
| Codificación/decodificación de cabecera de trama de datos  |       19.93 |
| Reensamblaje fuera de orden de 4 rutas de 1 MiB            |        6.99 |
| Recuperación SACK con 5% de pérdida de paquetes en 4 rutas |        0.75 |

Operación única: codificación/decodificación de cabecera de trama 60.8 ns, codificación/decodificación de ACK 104.0 ns; bucle de 1 k paquetes 1.07 ms (1.07 µs/paquete).
