Microbenchmark de Criterion en un solo equipo (Apple M2 Max (12 núcleos, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Rendimiento del análisis VT en una pantalla de 200×60:

![Rendimiento del análisis del terminal bbb-term con distintas cargas](https://x-0.kdns.fr/ERAnyL_rOVkRnOrk8yg-M2f461V94WPcdIP_6dHB46g)

La unidad de la tabla es `MiB/s`; cuanto mayor, mejor:

| Carga                      | Rendimiento |
| --------------- | -----: |
| SGR repetido               |      1039.1 |
| ASCII puro                 |       700.3 |
| Mezcla de ANSI/UTF-8       |       673.0 |
| Desplazamiento de pantalla |       507.5 |
| CJK puro                   |       315.8 |
| Mezcla de CJK              |       206.3 |

Codificación de diferencias: 19.7 µs, decodificación de diferencias: 30.4 µs, renderizado ANSI: 27.5 µs, predicción de pulsaciones de teclas: 44.2 ns.
