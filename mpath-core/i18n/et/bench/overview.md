Criterioni mikrobenchmark ühel masinal (Apple M2 Max (12 tuuma, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Andmetasandi läbilaskevõime:

![mpath-core andmekaalu kuumate teede läbivool](https://x-0.kdns.fr/G-rgqcejc-5XKwTs5fJg4t6G2HHV-ksXrOOA3lrN8fU)

Tabeli ühikud `GiB/s`, suurem on parem:

| Koormus                                     | Läbivool |
| ------------------------ | ----: |
| Andmerraamipea kodeerimine/dekodeerimine    |    19.93 |
| 1 MiB nelja tee mittejärjekorras taastamine |     6.99 |
| 4 teed 5% pakkide kadu SACK taastumine      |     0.75 |

Üksikoperatsioon: raamipea kodeerimine/dekodeerimine 60.8 ns, ACK kodeerimine/dekodeerimine 104.0 ns; 1k pakku loopback 1.07 ms (1.07 µs/pakku).
