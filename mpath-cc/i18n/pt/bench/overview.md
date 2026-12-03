Micro-benchmark Criterion em máquina única（Apple M2 Max（12 núcleos, 64 GiB）, macOS arm64, `rustc 1.102.0-nightly`）. Cada amostra executa uma enfileiragem de ACK, uma decisão de envio e um timestamp de envio:

![Latência de decisão individual por modo de congestão no mpath-cc](https://x-0.kdns.fr/sHyMUW05cTAVDiFjyR1H-v_UMCmRxuOOM7Wb8cdouzk)

Unidade na tabela: `ns/op`, menor é melhor:

| Modo      | Média |
| --------- | ---: |
| Highspeed |  83.1 |
| Smooth    |  54.5 |
| Balanced  |  45.2 |
