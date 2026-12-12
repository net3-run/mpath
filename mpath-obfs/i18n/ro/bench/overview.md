Micro-benchmark Criterion standalone (Apple M2 Max (12 nuclee, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Traversare dus-întors seal+open pe același buffer:

![Randamentul diferitelor algoritmi mpath-obfs în funcție de lungimea pachetului](https://x-0.kdns.fr/toIMjfC8eQyrdEw9IETTUrpUdtRg9T7GvhvwsTf7MTU)

Unitatea din tabel este `MiB/s`; cu cât mai mare, cu atât mai bine:

| Algoritm          |   64 B |  512 B |  1400 B |
| ----------------- | -----: | -----: | ------: |
| ihash obfs        | 3487.5 | 9627.7 | 11735.4 |
| AES-128-GCM       | 1028.7 | 2124.0 |  2117.4 |
| obfs + AEAD-128   |  934.1 | 1997.9 |  2041.6 |
| obfs + AEGIS-128L |  525.3 | 2853.8 |  4488.5 |
