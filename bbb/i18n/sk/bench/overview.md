Výsledky porovnania založené na geometrickom priemere z 9 heterogénnych fyzických strojov (rovnaký stroj a rovnaká frekvencia, deterministická kontrola `parity` prešla):

![Porovnanie zrýchlenia obfuskácie bbb a reálneho výkonu na viacerých hostiteľoch](https://x-0.kdns.fr/gS_lxeA4VqI5Ux4KB9oZQOgKp_P6Y_Ar1jmzUvPc5pk)

Prepustnosť sa uvádza v `MiB/s`, oneskorenie kodovanie/dekódovanie (round-trip) v `ns/op`:

| Bajty záťaže | mpath-obfs (MiB/s) | AES-128-GCM (MiB/s) | mpath-obfs (ns) | AES-128-GCM (ns) | Pomer zrýchlenia |
| -------- | -----------------: | ------------------: | --------------: | ---------------: | -----: |
| 64           |             1454.0 |               146.8 |            42.0 |            415.7 |            9.90x |
| 512          |             4663.7 |               199.9 |           104.7 |           2442.4 |           23.33x |
| 1400         |             5030.4 |               203.2 |           265.4 |           6569.1 |           24.75x |

Zhrnutie stavového automatu terminálu a multiplexovania zdieľaného portu (geometrický priemer):

| Metrika                                                 |           Meraný priemer |
| ------------------------------- | -----------------------: |
| `bbb-term` Analýza VT (200x60)                          |              144.4 MiB/s |
| `bbb-term` Rozdiel obrazovky / vykreslenie ANSI         |        86.9 us / 63.1 us |
| `bbb-term` Prediktívna odozva stisku kláves             |               11.6 ns/op |
| `HioMpMux` Forwardovanie zdieľaného portu – 4 relácie   | 31.4 Kpps (31.81 us/pkt) |
| RTT slučnej klávesy (P50 / P95)                         |           31.2 / 67.2 us |
| Omeškanie prepínania prechodu na iný port (UDP roaming) |                 260.9 us |
