Benchmarks micro Criterion monoposte (Apple M2 Max (12 cœurs, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Chaque échantillon effectue un enfilement d'ACK, une décision d'envoi et un horodatage d'envoi :

![Durée d'une décision par mode de congestion de mpath-cc](https://x-0.kdns.fr/sHyMUW05cTAVDiFjyR1H-v_UMCmRxuOOM7Wb8cdouzk)

L'unité du tableau est `ns/op`, plus la valeur est faible, meilleure elle est :

| Mode      | Moyenne |
| --------- | ---: |
| Highspeed |    83.1 |
| Smooth    |    54.5 |
| Balanced  |    45.2 |
