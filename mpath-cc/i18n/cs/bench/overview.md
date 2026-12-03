Mikroběžka Criterion na jednom stroji (Apple M2 Max (12 jader, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Každý vzorek provede jedno zařazení ACK do fronty, jedno rozhodnutí o odeslání a jedno časové značení odeslání:

![Trvání jednoho rozhodnutí pro jednotlivé režimy congestivity mpath-cc](https://x-0.kdns.fr/sHyMUW05cTAVDiFjyR1H-v_UMCmRxuOOM7Wb8cdouzk)

Jednotky v tabulce: `ns/op` – nižší je lepší:

| Režim     | Průměr |
| --------- | ---: |
| Highspeed |   83.1 |
| Smooth    |   54.5 |
| Balanced  |   45.2 |
