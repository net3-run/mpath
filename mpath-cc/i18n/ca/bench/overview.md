Microbenchmark Criterion en un sol equip (Apple M2 Max (12 nuclis, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Cada mostra completa una inserció a la cua d'ACK, una decisió d'enviament i una marca temporal d'enviament:

![Durada d'una sola decisió per mode de congestió de mpath-cc](https://x-0.kdns.fr/sHyMUW05cTAVDiFjyR1H-v_UMCmRxuOOM7Wb8cdouzk)

Les unitats de la taula són `ns/op`; més petit, millor:

| Mode      | Mitjana |
| --------- | ---: |
| Highspeed |    83.1 |
| Smooth    |    54.5 |
| Balanced  |    45.2 |
