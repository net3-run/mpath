Teste de loopback local (3 implementações × 2 cenários): mpath apresenta um fator global de ~1,5× em relação ao QUIC (throughput de fluxo 1,68×, P50 RTT 1,38×), enquanto em relação ao TCP o throughput de fluxo é 0,07× e o P50 RTT é 1,45×.

![Comparação do throughput de fluxo e RTT ponta a ponta do mpath-hio com concorrentes](https://x-0.kdns.fr/y1QNoZmdA-MNGNat_CK9AHWiWcabbgpnSNzuT3tMEcM)

## Comparação com concorrentes

### Throughput de fluxo

A unidade na tabela é `MiB/s`; quanto maior o valor, melhor:

| Implementação  | Throughput de fluxo | Relativo ao mpath | Relativo ao QUIC |
| ----- | -----: | ---------: | --------: |
| mpath |  278.4 |       1.00 |      1.68 |
| tcp   | 3846.4 |      13.82 |     23.23 |
| quinn |  165.6 |       0.59 |      1.00 |

### Latência de ida e volta

A unidade na tabela é `µs`; quanto menor o valor, melhor. O formato relativo ao QUIC/TCP é `razão P50 / razão P95`:

| Implementação  | P50 | P95 | Relativo ao QUIC (P50/P95) | Relativo ao TCP (P50/P95) |
| ----- | --: | --: | ------------------: | -----------------: |
| mpath |  29 |  41 |         0.73 / 0.76 |        1.45 / 1.41 |
| tcp   |  20 |  29 |         0.50 / 0.54 |        1.00 / 1.00 |
| quinn |  40 |  54 |         1.00 / 1.00 |        2.00 / 1.86 |

## Caminhos internos em hot path

Microbenchmark com Criterion em máquina única (Apple M2 Max (12 núcleos, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Caminhos em hot path de zero-copy e page pool:

![Tempo nos caminhos em hot path de zero-copy e memory pool do mpath-hio](https://x-0.kdns.fr/wMvU8or4ymoq3KBAC71TJjXrJBoCZXE87vsyIlL9Vn0)

A unidade na tabela é `ns/op`; quanto menor, melhor:

| Caminho                    | Média    |
| ----------------------- | -----: |
| GRO zero-copy compartilhado, 44 segmentos    |  187.2 |
| GRO com cópia, 44 segmentos          | 1590.4 |
| seal/open do page pool, 1380 B   |  183.6 |
| Cópia em heap seal/open, 1380 B |  179.3 |

Envio/recebimento em lote UDP 64×1380 em 352.0 µs (239.3 MiB/s); RTT de loopback TCP em 37.2 µs; timer wheel: 11.5 a 40.6 ns por sessão.

Para o detalhamento completo, consulte "Detalhes da avaliação de desempenho" ao final do documento.
