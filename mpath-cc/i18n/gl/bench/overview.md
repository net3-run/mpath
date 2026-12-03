Microbenchmark Criterion nunha única máquina (Apple M2 Max (12 núcleos, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Cada mostra completa unha entrada de ACK na cola, unha decisión de envío e unha marca de tempo de envío:

![mpath-cc: tempo de decisión individual por modo de conxestión](https://x-0.kdns.fr/sHyMUW05cTAVDiFjyR1H-v_UMCmRxuOOM7Wb8cdouzk)

Unidade na táboa: `ns/op`, cuto menor mellor:

| Modo      | Media |
| --------- | ---: |
| Highspeed |  83.1 |
| Smooth    |  54.5 |
| Balanced  |  45.2 |
