Vienas mašīnas Criterion mikrobendžs (Apple M2 Max (12 kodolu, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Katrs paraugs veic vienu ACK ierindēšanu, vienu sūtīšanas lēmumu un vienu sūtīšanas laika zīmi:

![mpath-cc: katra sastrādes režīma lēmuma pieņemšanas laiks](https://x-0.kdns.fr/sHyMUW05cTAVDiFjyR1H-v_UMCmRxuOOM7Wb8cdouzk)

Tabulā izmantotā mērvienība `ns/op` (jo mazāks, jo labāks):

| Režīms    | Vidējais |
| --------- | ---: |
| Highspeed |     83.1 |
| Smooth    |     54.5 |
| Balanced  |     45.2 |
