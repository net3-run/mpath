Résultats de comparaison en moyenne géométrique sur 9 machines hétérogènes physiques (même machine, même fréquence, validation déterministe du `parity` réussie) :

![Comparaison de l'accélération par obscurcissement bbb et des performances multi-hôtes sur machines réelles](https://x-0.kdns.fr/gS_lxeA4VqI5Ux4KB9oZQOgKp_P6Y_Ar1jmzUvPc5pk)

L'unité de débit est `MiB/s`, celle de la latence de codage/décodage aller-retour est `ns/op` :

| Octets de charge | mpath-obfs (MiB/s) | AES-128-GCM (MiB/s) | mpath-obfs (ns) | AES-128-GCM (ns) | Ratio d'accélération |
| -------- | -----------------: | ------------------: | --------------: | ---------------: | -----: |
| 64               |             1454.0 |               146.8 |            42.0 |            415.7 |                9.90x |
| 512              |             4663.7 |               199.9 |           104.7 |           2442.4 |               23.33x |
| 1400             |             5030.4 |               203.2 |           265.4 |           6569.1 |               24.75x |

Récapitulatif de la machine à états du terminal et de la multiplexation de port partagé (moyenne géométrique) :

| Indicateur                                       |          Moyenne mesurée |
| ------------------------------- | -----------------------: |
| Analyse VT de `bbb-term` (200x60)                |              144.4 MiB/s |
| Diff d'écran / rendu ANSI de `bbb-term`          |        86.9 us / 63.1 us |
| Réponse à la prédiction de touche de `bbb-term`  |               11.6 ns/op |
| Forwarding de port partagé 4 sessions `HioMpMux` | 31.4 Kpps (31.81 us/pkt) |
| RTT des touches en boucle (P50 / P95)            |           31.2 / 67.2 us |
| Latence de bascule de roaming sur port UDP       |                 260.9 us |
