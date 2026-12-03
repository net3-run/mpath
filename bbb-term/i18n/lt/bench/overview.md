Viename kompiuteryje atliktas Criterion mikrotestavimas (Apple M2 Max (12 branduolių, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). 200×60 ekrano VT analizavimo pralaidumas:

![bbb-term terminalo skirtingų apkrovų parsavimo pralaidumas](https://x-0.kdns.fr/ERAnyL_rOVkRnOrk8yg-M2f461V94WPcdIP_6dHB46g)

Lentelėje vienetai `MiB/s`, kuo didesnis, tuo geriau:

| Apkrova             | Pralaidumas |
| --------------- | -----: |
| Pasikartojantis SGR |      1039,1 |
| Tvarus ASCII        |       700,3 |
| Mišrus ANSI/UTF-8   |       673,0 |
| Ekrano slinkimas    |       507,5 |
| Tvarus CJK          |       315,8 |
| Mišrus CJK          |       206,3 |

Skirtumo kodavimas 19,7 µs, skirtumo dekodavimas 30,4 µs, ANSI atvaizdavimas 27,5 µs, klavišų prognozavimas 44,2 ns.
