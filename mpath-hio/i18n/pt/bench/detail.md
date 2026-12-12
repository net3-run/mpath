### Comparação ponta a ponta local

Ambiente de avaliação: Apple M2 Max (12 núcleos, 64 GiB), macOS aarch64; parity `0x325c8c49406cb3d4`.

#### Taxa de transferência

As unidades na tabela são `MiB/s`; valores maiores são melhores. O fator relativo é a implementação atual dividida pela implementação de referência correspondente:

| Implementação  | stream | Rel. mpath | Rel. tcp | Rel. quinn |
| ----- | -----: | ---------: | -------: | ---------: |
| mpath |  278.4 |       1.00 |     0.07 |       1.68 |
| tcp   | 3846.4 |      13.82 |     1.00 |      23.23 |
| quinn |  165.6 |       0.59 |     0.04 |       1.00 |

#### Latência de ida e volta

As unidades na tabela são `µs`; valores menores são melhores:

| Implementação  | P50 | P95 | Rel. mpath P50 | Rel. mpath P95 |
| ----- | --: | --: | -------------: | -------------: |
| mpath |  29 |  41 |           1.00 |           1.00 |
| tcp   |  20 |  29 |           0.69 |           0.71 |
| quinn |  40 |  54 |           1.38 |           1.32 |

Comandos de reprodução:

```sh
cargo bench -p mpath-hio --bench hio_compare -- --json
```

Dados brutos: [mpath-hio/bench/data/local.json](https://atomgit.com/net3/mpath/tree/main/mpath-hio/bench/data/local.json).

### Caminho quente interno

Data da avaliação: 2026-12-01; Apple M2 Max (12 núcleos, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

#### Cópia zero e pool de páginas

As unidades de latência na tabela são `ns`; as unidades de throughput são `GiB/s`.

| Caminho                    |   Latência |  Throughput |
| ----------------------- | -----: | ----: |
| GRO zero-copy compartilhado 44 segmentos    |  187.2 | 302.0 |
| GRO cópia 44 segmentos          | 1590.4 |  35.6 |
| Pool de páginas seal/open 1380 B   |  183.6 |   7.0 |
| Cópia em heap seal/open 1380 B |  179.3 |   7.2 |

O throughput de GRO é calculado pelo número de bytes fatiados ou copiados, sem incluir o processamento de protocolo subsequente; os caminhos de pool de páginas e heap incluem um ciclo completo de seal/open.

#### Varredura periódica

As unidades de tempo total na tabela são `ns`; o tempo por sessão é o total distribuído pelo número de sessões.

| Nº de sessões |    Tempo total | Por sessão |
| ------ | --------: | -----: |
| 1      |      40.6 |   40.6 |
| 64     |     831.8 |   13.0 |
| 1024   |  12,930.3 |   12.6 |
| 10000  | 115,319.5 |   11.5 |

#### UDP e TCP

As unidades de latência na tabela são `µs`; as unidades de throughput são `MiB/s`.

| Referência                 |  Latência |  Throughput |
| -------------------- | ----: | ----: |
| UDP 64×1380 envio/recebimento em lote | 352.0 | 239.3 |
| TCP ida e volta loopback 1380 B  |  37.2 |  70.8 |

#### Método de avaliação

O caminho compartilhado de GRO apenas faz fatiamento de superpacotes de 44 segmentos; o caminho de cópia replica os mesmos bytes; os caminhos de pool de páginas e heap completam um ciclo de seal/open de 1380 bytes. A referência de UDP envia e recupera 64 datagramas de 1380 bytes por rodada; a referência de TCP completa uma ida e volta em uma conexão loopback; a varredura periódica executa uma upsert e uma varredura de expiração para 1, 64, 1024 e 10000 sessões.

#### Reprodução

```sh
cargo bench -p mpath-hio --bench hio_hotpath
```
