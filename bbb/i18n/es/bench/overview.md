Resultados comparativos con media geométrica, basados en 9 equipos físicos heterogéneos (misma frecuencia en el mismo equipo y verificación determinista de `parity` superada):

![Comparación entre la aceleración de la ofuscación de bbb y el rendimiento en equipos físicos multihost](https://x-0.kdns.fr/gS_lxeA4VqI5Ux4KB9oZQOgKp_P6Y_Ar1jmzUvPc5pk)

El caudal se expresa en `MiB/s` y la latencia de ida y vuelta de codificación y decodificación, en `ns/op`:

| Bytes de carga útil | mpath-obfs (MiB/s) | AES-128-GCM (MiB/s) | mpath-obfs (ns) | AES-128-GCM (ns) | Factor de aceleración |
| -------- | -----------------: | ------------------: | --------------: | ---------------: | -----: |
| 64                  |             1454.0 |               146.8 |            42.0 |            415.7 |                 9.90x |
| 512                 |             4663.7 |               199.9 |           104.7 |           2442.4 |                23.33x |
| 1400                |             5030.4 |               203.2 |           265.4 |           6569.1 |                24.75x |

Resumen de la máquina de estados del terminal y de la multiplexación con puerto compartido (media geométrica):

| Métrica                                                         |             Media medida |
| ------------------------------- | -----------------------: |
| Análisis VT de `bbb-term` (200x60)                              |              144.4 MiB/s |
| Diferencias de pantalla / renderizado ANSI de `bbb-term`        |        86.9 us / 63.1 us |
| Respuesta predictiva a las pulsaciones de teclas de `bbb-term`  |               11.6 ns/op |
| Reenvío con puerto compartido para 4 sesiones de `HioMpMux`     | 31.4 Kpps (31.81 us/pkt) |
| RTT de pulsaciones de teclas en bucle local (P50 / P95)         |           31.2 / 67.2 us |
| Latencia de conmutación al cambiar de puerto UDP en itinerancia |                 260.9 us |
