Isang Criterion microbenchmark sa iisang makina (Apple M2 Max (12 core, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Bawat sample ay nagtatapos ng isang ACK enqueue, isang send decision, at isang send timestamp:

![mpath-cc: oras ng isang desisyon bawat mode ng congestion](https://x-0.kdns.fr/sHyMUW05cTAVDiFjyR1H-v_UMCmRxuOOM7Wb8cdouzk)

Ang yunit sa talahanayan ay `ns/op`; mas mababa, mas maganda:

| Mode      | Mean |
| --------- | ---: |
| Highspeed | 83.1 |
| Smooth    | 54.5 |
| Balanced  | 45.2 |
