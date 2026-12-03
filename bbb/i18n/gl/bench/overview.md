Resultados de comparación en media xeométrica baseados en 9 máquinas heteroxéneas reais (mesma máquina, mesma frecuencia; verificación determinística de `parity` superada):

![bbb: aceleración de ofuscación e comparación de rendemento en múltiples máquinas reais](https://x-0.kdns.fr/gS_lxeA4VqI5Ux4KB9oZQOgKp_P6Y_Ar1jmzUvPc5pk)

A unidade de caudal é `MiB/s`, e a unidade de latencia de codificación/descodificación de ida e volta é `ns/op`:

| Bytes de carga | mpath-obfs (MiB/s) | AES-128-GCM (MiB/s) | mpath-obfs (ns) | AES-128-GCM (ns) | Factor de aceleración |
| -------- | -----------------: | ------------------: | --------------: | ---------------: | -----: |
| 64             |             1454.0 |               146.8 |            42.0 |            415.7 |                 9.90x |
| 512            |             4663.7 |               199.9 |           104.7 |           2442.4 |                23.33x |
| 1400           |             5030.4 |               203.2 |           265.4 |           6569.1 |                24.75x |

Resumo da máquina de estados do terminal e da multiplexación de porto compartido (media xeométrica):

| Métrica                                               |             Media medida |
| ------------------------------- | -----------------------: |
| `bbb-term` análise VT (200x60)                        |              144.4 MiB/s |
| `bbb-term` diferenza de pantalla / renderizado ANSI   |        86.9 us / 63.1 us |
| `bbb-term` resposta á predición de teclas             |               11.6 ns/op |
| `HioMpMux` reenvío de porto compartido para 4 sesións | 31.4 Kpps (31.81 us/pkt) |
| RTT de tecla en bucle (P50 / P95)                     |           31.2 / 67.2 us |
| Latencia de conmutación de migración de porto UDP     |                 260.9 us |
