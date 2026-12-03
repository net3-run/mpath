Data da avaliação: 2026-12-01; Apple M2 Max (12 núcleos, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Análise de VT

Os valores da tabela estão em `MiB/s`; quanto maior, melhor. A entrada é sempre um quadro de uma tela de 200×60.

| Carga                                     | Throughput |
| --------------------------- | -----: |
| SGR repetido                              |     1039.1 |
| ASCII puro                                |      700.3 |
| ANSI/UTF-8 misto                          |      673.0 |
| Rolagem intensiva                         |      507.5 |
| CJK puro                                  |      315.8 |
| CJK misto                                 |      206.3 |
| ANSI/UTF-8 misto (com instantâneo retido) |      662.9 |

### Diferenças e renderização

A unidade na tabela é `µs`; quanto menor, melhor.

| Operação                                                   | Média |
| ------------------------ | ----: |
| Codificação de diferenças                                  | 19.67 |
| Codificação de diferenças (gravação em buffer reutilizado) | 19.90 |
| Round-trip de diferenças                                   | 51.40 |
| Decodificação de diferenças                                | 30.39 |
| Renderização ANSI                                          | 27.46 |
| Codificação de diferenças de célula única                  | 0.419 |
| Renderização ANSI de célula única                          | 0.427 |
| Codificação de diferenças de rolagem                       | 1.383 |
| Renderização ANSI de rolagem                               | 1.202 |

### Previsão e sincronização de estado

As previsões na tabela estão em `ns`; as demais, em `µs`.

| Benchmark                                           | Média |
| ---------------------- | ----: |
| Previsão de teclas                                  |  44.2 |
| Codificação de diferenças com dicionário SSP        | 47.91 |
| Remontagem fora de ordem de fragmentos SSP de 280 B | 88.01 |

### Metodologia de avaliação

Na análise de VT, quadros de 200×60 pré-gerados são inseridos repetidamente, cobrindo ASCII puro, CJK, SGR e rolagem intensiva; as diferenças e a renderização são medidas separadamente em telas completas e em alterações de uma única célula; a previsão mede o enfileiramento de uma tecla e o eco local; nos testes de fragmentos SSP, medem-se a compressão de 40 quadros e a remontagem fora de ordem de 280 bytes.

### Reprodução

```sh
cargo bench -p bbb-term --bench term_hotpath
```
