Micro-feincnod Criterion ar un peiriant (Apple M2 Max (12 craidd, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Trwybwn y plân ddata:

![Trwybwn llwybr poeth plân ddata mpath-core](https://x-0.kdns.fr/G-rgqcejc-5XKwTs5fJg4t6G2HHV-ksXrOOA3lrN8fU)

Yr uned yn y tabl yw `GiB/s`; po fwyaf, gorau:

| Llwyth                                                    | Trwybwn |
| ------------------------ | ----: |
| Codio/dadgodio penawdau fframiau data                     |   19.93 |
| Ailgynnull 1 MiB o ddata allan o drefn dros bedwar llwybr |    6.99 |
| Adferiad SACK gyda 4 llwybr a 5% o golled pecynnau        |    0.75 |

Fesul gweithrediad: codio/dadgodio pennawd ffrâm 60.8 ns, codio/dadgodio ACK 104.0 ns; dolen ôl 1k o becynnau 1.07 ms (1.07 µs/pecyn).
