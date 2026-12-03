Microbenchmark Criterion su singola macchina (Apple M2 Max (12 core, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Ogni campione esegue una messa in coda ACK, una decisione di invio e un timestamp di invio:

![mpath-cc: tempo di decisione singola per ciascuna modalità di congestione](https://x-0.kdns.fr/sHyMUW05cTAVDiFjyR1H-v_UMCmRxuOOM7Wb8cdouzk)

Unità nella tabella: `ns/op`, più basso è meglio:

| Modalità  | Media |
| --------- | ---: |
| Highspeed |  83.1 |
| Smooth    |  54.5 |
| Balanced  |  45.2 |
