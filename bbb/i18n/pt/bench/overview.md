Resultado comparativo pela média geométrica com base em 9 máquinas físicas heterogêneas (mesma máquina, mesma frequência, verificação determinística de `parity` aprovada):

![Comparação entre a aceleração de ofuscação do bbb e o desempenho em máquinas físicas multi-hospedeiro](https://x-0.kdns.fr/gS_lxeA4VqI5Ux4KB9oZQOgKp_P6Y_Ar1jmzUvPc5pk)

Unidade de vazão: `MiB/s`; unidade de latência de codificação/descodificação ida-e-volta: `ns/op`:

| Bytes de carga | mpath-obfs (MiB/s) | AES-128-GCM (MiB/s) | mpath-obfs (ns) | AES-128-GCM (ns) | Fator de aceleração |
| -------- | -----------------: | ------------------: | --------------: | ---------------: | -----: |
| 64             |             1454.0 |               146.8 |            42.0 |            415.7 |               9.90x |
| 512            |             4663.7 |               199.9 |           104.7 |           2442.4 |              23.33x |
| 1400           |             5030.4 |               203.2 |           265.4 |           6569.1 |              24.75x |

Resumo da máquina de estados do terminal e da multiplexação de porta compartilhada (média geométrica):

| Métrica                                                            |             Média medida |
| ------------------------------- | -----------------------: |
| Análise VT de `bbb-term` (200x60)                                  |              144,4 MiB/s |
| Diferença de tela / renderização ANSI de `bbb-term`                |        86,9 us / 63,1 us |
| Resposta de previsão de tecla de `bbb-term`                        |               11,6 ns/op |
| Encaminhamento de porta compartilhada para 4 sessões do `HioMpMux` | 31,4 Kpps (31,81 us/pkt) |
| RTT de tecla em loop (P50 / P95)                                   |           31,2 / 67,2 us |
| Latência de comutação de roaming e troca de porta UDP              |                 260,9 us |
