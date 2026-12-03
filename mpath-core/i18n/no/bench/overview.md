Mikrobenchmarks med Criterion på én maskin (Apple M2 Max (12 kjerner, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Gjennomstrømning i dataplanet:

![Gjennomstrømning på hot path i dataplanet til mpath-core](https://x-0.kdns.fr/G-rgqcejc-5XKwTs5fJg4t6G2HHV-ksXrOOA3lrN8fU)

Enheten i tabellen er `GiB/s`; høyere verdier er bedre:

| Arbeidsbelastning                                                    | Gjennomstrømning |
| ------------------------ | ----: |
| Koding og dekoding av datarammehoder                                 |            19.93 |
| Reassemblering av 1 MiB over fire stier med pakker i feil rekkefølge |             6.99 |
| SACK-gjenoppretting over 4 stier med 5 % pakketap                    |             0.75 |

Enkeltoperasjoner: koding og dekoding av rammehode 60.8 ns, koding og dekoding av ACK 104.0 ns; loopback med 1k pakker 1.07 ms (1.07 µs/pakke).
