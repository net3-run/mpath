Criterion-Mikrobenchmark auf einem einzelnen Rechner (Apple M2 Max (12 Kerne, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Durchsatz der Datenebene:

![Hot-Path-Durchsatz der Datenebene von mpath-core](https://x-0.kdns.fr/G-rgqcejc-5XKwTs5fJg4t6G2HHV-ksXrOOA3lrN8fU)

Tabelleneinheit: `GiB/s`; je höher, desto besser:

| Last                                                     | Durchsatz |
| ------------------------ | ----: |
| Kodierung/Dekodierung von Datenframe-Headern             |     19.93 |
| Out-of-Order-Reassemblierung von 1 MiB über vier Pfade   |      6.99 |
| SACK-Wiederherstellung über 4 Pfade bei 5 % Paketverlust |      0.75 |

Pro Vorgang: Kodierung/Dekodierung des Frame-Headers 60.8 ns, Kodierung/Dekodierung von ACKs 104.0 ns; Loopback mit 1k Paketen 1.07 ms (1.07 µs/Paket).
