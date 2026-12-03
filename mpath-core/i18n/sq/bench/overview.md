Mikrobenchmark Criterion në një makinë të vetme (Apple M2 Max (12 bërthama, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Kapaciteti kalues i planit të të dhënave:

![Kapaciteti kalues i shtegut të nxehtë të planit të të dhënave në mpath-core](https://x-0.kdns.fr/G-rgqcejc-5XKwTs5fJg4t6G2HHV-ksXrOOA3lrN8fU)

Në tabelë njësia është `GiB/s`, sa më e madhe, aq më mirë:

| Ngarkesa                                           | Kapaciteti kalues |
| ------------------------ | ----: |
| Kodimi/dekodimi i kokës së kuadrit të të dhënave   |             19.93 |
| Riasemblimi i 1 MiB jashtë rendit në katër shtigje |              6.99 |
| Rikuperimi SACK në 4 shtigje me 5% humbje paketash |              0.75 |

Për një operacion të vetëm: kodimi/dekodimi i kokës së kuadrit 60.8 ns, kodimi/dekodimi i ACK-së 104.0 ns; loopback i 1k paketave 1.07 ms (1.07 µs/paketë).
