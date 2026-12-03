Jednopočítačový mikrobencík Criterion (Apple M2 Max (12 jadier, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Každá vzorka uskutoční jedno zaradenie ACK do fronty, jedno rozhodnutie o odoslaní a jedno razietko odoslania:

![Čas jedného rozhodnutia v jednotlivých režimoch preplnenia mpath-cc](https://x-0.kdns.fr/sHyMUW05cTAVDiFjyR1H-v_UMCmRxuOOM7Wb8cdouzk)

Jednotka v tabuľke je `ns/op`, menšia je lepšia:

| Režim     | Priemer |
| --------- | ---: |
| Highspeed |    83.1 |
| Smooth    |    54.5 |
| Balanced  |    45.2 |
