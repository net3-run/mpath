Mîkro-benchmarka Criterion ya makîneyekê (Apple M2 Max (12 kor, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Rêjeya derbasbûna rûyê daneyan:

![Rêjeya derbasbûna rêka germ a rûyê daneyan ya mpath-core](https://x-0.kdns.fr/G-rgqcejc-5XKwTs5fJg4t6G2HHV-ksXrOOA3lrN8fU)

Yek di tabloyê de `GiB/s` e; çiqas mezintir, ewqas baştir:

| Bar                                                 | Derbasbûn |
| ------------------------ | ----: |
| Kodkirin û dekodkirina serê çarçoweya daneyan       |     19.93 |
| Ji nû ve sazkirina ne-rêzkirî ya çar rêyan ya 1 MiB |      6.99 |
| Vegerandina SACK ya 4 rêyan bi 5% windabûna paketan |      0.75 |

Ji bo her operasyonekê: kodkirin û dekodkirina serê çarçoweyê 60.8 ns, kodkirin û dekodkirina ACK 104.0 ns; loopbacka 1k paketan 1.07 ms (1.07 µs/paket).
