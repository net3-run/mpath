Data de avaliação: 2026-12-01; Apple M2 Max (12 núcleos, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Latência do plano de dados

Unidade na tabela: `ns`, quanto menor, melhor; loopback de 1k pacotes medido por pacote.

| Benchmark                                                 |       Média |
| ------------------------ | ----------: |
| Codificação/decodificação do cabeçalho de quadro de dados |        60.8 |
| Codificação/decodificação de quadro ACK                   |       104.0 |
| Loopback de 1k pacotes TX/RX (por pacote)                 |     1,067.6 |
| Reconstrução fora da ordem em 4 vias, 1 MiB               |   139,725.3 |
| Recuperação SACK com 5% de perda em 4 caminhos            | 1,610,945.6 |

### Vazão do plano de dados

Unidade na tabela: `GiB/s`, quanto maior, melhor.

| Benchmark                                                 | Vazão |
| ------------------------ | ----: |
| Codificação/decodificação do cabeçalho de quadro de dados | 19.93 |
| Reconstrução fora da ordem em 4 vias, 1 MiB               |  6.99 |
| Recuperação SACK com 5% de perda em 4 caminhos            |  0.75 |

Loopback de 1k pacotes: 0,94 Mpps.

### Método de avaliação

Cada benchmark faz aquecimento independente de 3 s, em seguida coletam-se 100 amostras para obter a média. A codificação/decodificação do cabeçalho de quadro e do ACK usa carga de 1300 bytes; a recuperação em 4 caminhos fixa 5% de perda e 1,3 MB no total; a reconstrução fora da ordem usa mensagem de 1 MiB, com cada bloco chegando em desordem.

### Reprodução

```sh
cargo bench -p mpath-core --bench core_hotpath
```
