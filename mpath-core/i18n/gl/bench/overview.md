Microbenchmarks de Criterion nun único equipo (Apple M2 Max (12 núcleos, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Rendemento do plano de datos:

![Ancho de banda do camiño crítico do plano de datos de mpath-core](https://x-0.kdns.fr/G-rgqcejc-5XKwTs5fJg4t6G2HHV-ksXrOOA3lrN8fU)

A unidade na táboa é `GiB/s`; canto maior, mellor:

| Carga                                                        | Ancho de banda |
| ------------------------ | ----: |
| Codificación e decodificación do cabeceiro de cadro de datos |          19.93 |
| Reagrupamento fora de orde de catro camiños de 1 MiB         |           6.99 |
| Recuperación SACK con 5 % de perda de paquetes en 4 camiños  |           0.75 |

Operación unitaria: codificación e decodificación do cabeceiro de cadro 60.8 ns, codificación e decodificación de ACK 104.0 ns; bucle de 1k de paquetes 1.07 ms (1.07 µs/paquete).
