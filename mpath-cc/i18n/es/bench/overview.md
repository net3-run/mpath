Microbenchmark Criterion en máquina única (Apple M2 Max (12 núcleos, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Cada muestra completa un encolamiento de ACK, una decisión de envío y una marca de tiempo de envío:

![Tiempo por decisión individual de cada modo de congestión de mpath-cc](https://x-0.kdns.fr/sHyMUW05cTAVDiFjyR1H-v_UMCmRxuOOM7Wb8cdouzk)

La unidad en la tabla es `ns/op`; cuanto menor, mejor:

| Modo      | Media |
| --------- | ---: |
| Highspeed |  83.1 |
| Smooth    |  54.5 |
| Balanced  |  45.2 |
