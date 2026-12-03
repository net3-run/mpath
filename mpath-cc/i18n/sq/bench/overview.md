Mikro-benchmark me Criterion në një makinë të vetme (Apple M2 Max (12 bërthoma, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Çdo shembull përfundon një futje ACK në radhë, një vendim dërgimi dhe një timestamp dërgimi:

![Koha e vendimit të vetëm për çdo mënyrë kongestioni mpath-cc](https://x-0.kdns.fr/sHyMUW05cTAVDiFjyR1H-v_UMCmRxuOOM7Wb8cdouzk)

Njësia në tabelë `ns/op`, sa më e vogël aq më mirë:

| Mënyrë    | Mesatarja |
| --------- | ---: |
| Highspeed |      83.1 |
| Smooth    |      54.5 |
| Balanced  |      45.2 |
