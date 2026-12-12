Proba local de bucle de retorno (3 implementacións × 2 tipos de escenarios): mpath ofrece aproximadamente 1,5 veces máis ca QUIC en termos globais (rendemento do fluxo 1,68 veces superior, P50 RTT 1,38 veces superior), mentres que o rendemento do fluxo respecto a TCP é de 0,07 veces e o P50 RTT é 1,45 veces superior.

![Comparación de mpath-hio coa competencia en rendemento do fluxo e RTT de extremo a extremo](https://x-0.kdns.fr/y1QNoZmdA-MNGNat_CK9AHWiWcabbgpnSNzuT3tMEcM)

## Comparación coa competencia

### Rendemento do fluxo

A unidade da táboa é `MiB/s`; canto maior sexa o valor, mellor:

| Implementación  | Rendemento do fluxo | Relativo a mpath | Relativo a QUIC |
| ----- | -----: | ---------: | --------: |
| mpath |  278.4 |       1.00 |      1.68 |
| tcp   | 3846.4 |      13.82 |     23.23 |
| quinn |  165.6 |       0.59 |      1.00 |

### Latencia de ida e volta

A unidade da táboa é `µs`; canto menor sexa o valor, mellor. O formato relativo a QUIC/TCP é `relación P50 / relación P95`:

| Implementación  | P50 | P95 | Relativo a QUIC (P50/P95) | Relativo a TCP (P50/P95) |
| ----- | --: | --: | ------------------: | -----------------: |
| mpath |  29 |  41 |         0.73 / 0.76 |        1.45 / 1.41 |
| tcp   |  20 |  29 |         0.50 / 0.54 |        1.00 / 1.00 |
| quinn |  40 |  54 |         1.00 / 1.00 |        2.00 / 1.86 |

## Camiño quente interno

Microbenchmark de Criterion nunha soa máquina (Apple M2 Max (12 núcleos, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Camiños quentes de copia cero e conxunto de páxinas:

![Tempo dos camiños quentes de copia cero e conxunto de memoria de mpath-hio](https://x-0.kdns.fr/wMvU8or4ymoq3KBAC71TJjXrJBoCZXE87vsyIlL9Vn0)

A unidade da táboa é `ns/op`; canto menor sexa, mellor:

| Camiño                    |   Media |
| ----------------------- | -----: |
| GRO copia cero compartida 44 segmentos    |  187.2 |
| GRO con copia 44 segmentos          | 1590.4 |
| Conxunto de páxinas seal/open 1380 B   |  183.6 |
| Copia no heap seal/open 1380 B |  179.3 |

EnVío e recepción por lotes UDP de 64×1380: 352.0 µs (239.3 MiB/s); RTT de bucle de retorno TCP 37.2 µs; rolda de temporizador por sesión de 11.5 a 40.6 ns.

O desglose completo por apartados figura ao final do documento en «Detalles da avaliación de rendemento».
