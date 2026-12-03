Benchmarker mikro Criterion satu mesin (Apple M2 Max (12 teras, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Setiap sampel melengkapkan satu penstruan ACK, satu keputusan hantar, dan satu setempuh masa hantar:

![Masa satu keputusan bagi setiap mod sesak mpath-cc](https://x-0.kdns.fr/sHyMUW05cTAVDiFjyR1H-v_UMCmRxuOOM7Wb8cdouzk)

Unit dalam jadual ialah `ns/op`; semakin kecil, semakin baik:

| Mod       | Purata |
| --------- | ---: |
| Highspeed |   83.1 |
| Smooth    |   54.5 |
| Balanced  |   45.2 |
