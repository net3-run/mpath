Einskild maskin Criterion-mikrobenchmark (Apple M2 Max (12 kjernar, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Dataplane-gjennomstrøyming:

![Gjennomstrøyming på varmpen i dataplanet i mpath-core](https://x-0.kdns.fr/G-rgqcejc-5XKwTs5fJg4t6G2HHV-ksXrOOA3lrN8fU)

Einingar i tabellen: `GiB/s`, større er betre:

| Last                                          | Gjennomstrøyming |
| ------------------------ | ----: |
| Koding/avkoding av datarammehovud             |            19.93 |
| 1 MiB fire-veggs ikkje-rekkefølge-samansetnad |             6.99 |
| 4 veggar, 5 % pakketap, SACK-gjenoppretting   |             0.75 |

Einskild operasjon: rammehovud-koding/avkoding 60,8 ns, ACK-koding/avkoding 104,0 ns; 1k-pakke-loopback 1,07 ms (1,07 µs/pakke).
