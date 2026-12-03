Microbenchmark Criterion em máquina única (Apple M2 Max (12 núcleos, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Throughput do plano de dados:

![Throughput do caminho quente do plano de dados do mpath-core](https://x-0.kdns.fr/G-rgqcejc-5XKwTs5fJg4t6G2HHV-ksXrOOA3lrN8fU)

Unidades na tabela: `GiB/s`, quanto maior, melhor:

| Carga                                                     | Throughput |
| ------------------------ | ----: |
| Codificação/decodificação de cabeçalho de quadro de dados |      19.93 |
| Reordenação de 1 MiB em quatro caminhos                   |       6.99 |
| Recuperação SACK com 5% de perda em 4 caminhos            |       0.75 |

Operação individual: codificação/decodificação de cabeçalho de quadro 60.8 ns, codificação/decodificação de ACK 104.0 ns; loop de 1k pacotes 1.07 ms (1.07 µs/pacote).
