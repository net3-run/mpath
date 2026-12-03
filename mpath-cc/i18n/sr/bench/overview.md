Једномашински Criterion микробенчмарк (Apple M2 Max (12 језгра, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Сваки примерак завршава једно добацање ACK-а у ред, једну одлуку о слању и један временски печат слања:

![mpath-cc трошак једне одлуке по режиму контроле гужве](https://x-0.kdns.fr/sHyMUW05cTAVDiFjyR1H-v_UMCmRxuOOM7Wb8cdouzk)

Јединице у табели `ns/op`, мање је боље:

| Режим     | Просек |
| --------- | ---: |
| Highspeed |   83.1 |
| Smooth    |   54.5 |
| Balanced  |   45.2 |
