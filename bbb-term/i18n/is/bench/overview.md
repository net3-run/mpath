Criterion örviðmið á einni vél (Apple M2 Max (12 kjarna, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Gegnumflæði VT-þáttunar fyrir 200×60 skjá:

![bbb-term afköst terminalþáttunar fyrir mismunandi álag](https://x-0.kdns.fr/ERAnyL_rOVkRnOrk8yg-M2f461V94WPcdIP_6dHB46g)

Einingin í töflunni er `MiB/s`, hærra gildi er betra:

| Vinnuálag          | Gegnumflæði |
| --------------- | -----: |
| Endurtekið SGR     |      1039.1 |
| Hreint ASCII       |       700.3 |
| Blandað ANSI/UTF-8 |       673.0 |
| Skrunflóð          |       507.5 |
| Hreint CJK         |       315.8 |
| Blandað CJK        |       206.3 |

Diff-kóðun 19.7 µs, diff-afkóðun 30.4 µs, ANSI-teikning 27.5 µs, lyklaspá 44.2 ns.
