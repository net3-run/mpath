Microbenchmarks Criterion sur une seule machine (Apple M2 Max (12 cœurs, 64 Gio), macOS arm64, `rustc 1.102.0-nightly`). Débit du plan de données :

![Débit des chemins critiques du plan de données de mpath-core](https://x-0.kdns.fr/G-rgqcejc-5XKwTs5fJg4t6G2HHV-ksXrOOA3lrN8fU)

L’unité dans le tableau est `GiB/s` ; plus la valeur est élevée, mieux c’est :

| Charge                                              | Débit |
| ------------------------ | ----: |
| Encodage/décodage des en-têtes de trames de données | 19,93 |
| Réassemblage désordonné de 1 MiB sur quatre chemins |  6,99 |
| Récupération SACK avec 5 % de pertes sur 4 chemins  |  0,75 |

Par opération : encodage/décodage des en-têtes de trames en 60,8 ns, encodage/décodage des ACK en 104,0 ns ; bouclage de 1 000 paquets en 1,07 ms (1,07 µs/paquet).
