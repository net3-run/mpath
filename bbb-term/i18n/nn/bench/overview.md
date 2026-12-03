Einskildmaskin Criterion-mikrobenchmark (Apple M2 Max (12 kjernar, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). VT-tolkingsgjennomstrømming på ein 200×60-skjerm:

![bbb-term terminaltolking gjennomstrømming per belastning](https://x-0.kdns.fr/ERAnyL_rOVkRnOrk8yg-M2f461V94WPcdIP_6dHB46g)

Eininga i tabellen er `MiB/s`, høgare er betre:

| Belastning           | Gjennomstrømming |
| --------------- | -----: |
| Gjenteken SGR        |           1039,1 |
| Rein ASCII           |            700,3 |
| Blanda ANSI/UTF-8    |            673,0 |
| Rullande skjermflaum |            507,5 |
| Rein CJK             |            315,8 |
| CJK blanda           |            206,3 |

Differensialkoding 19,7 µs, differensialdekoding 30,4 µs, ANSI-rendering 27,5 µs, tastetrykkprediksjon 44,2 ns.
