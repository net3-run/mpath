Mikrobenchmark Criterion na enem računalniku (Apple M2 Max (12 jeder, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Prepustnost razčlenjevanja VT za zaslon 200×60:

![Prepustnost razčlenjevanja terminala bbb-term pri različnih obremenitvah](https://x-0.kdns.fr/ERAnyL_rOVkRnOrk8yg-M2f461V94WPcdIP_6dHB46g)

Enota v tabeli je `MiB/s`, večja vrednost je boljša:

| Obremenitev       | Prepustnost |
| --------------- | -----: |
| Ponovljeni SGR    |      1039.1 |
| Samo ASCII        |       700.3 |
| Mešani ANSI/UTF-8 |       673.0 |
| Drsenje zaslona   |       507.5 |
| Samo CJK          |       315.8 |
| Mešani CJK        |       206.3 |

Kodiranje razlik 19.7 µs, dekodiranje razlik 30.4 µs, upodabljanje ANSI 27.5 µs, napovedovanje pritiskov tipk 44.2 ns.
