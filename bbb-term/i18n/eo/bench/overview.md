Unu-maŝinaj Criterion-mikroetalonoj (Apple M2 Max (12 kernoj, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Trairpovo de VT-analizado por ekrano 200×60:

![Trairpovo de la analizado de la terminalo bbb-term por diversaj ŝarĝoj](https://x-0.kdns.fr/ERAnyL_rOVkRnOrk8yg-M2f461V94WPcdIP_6dHB46g)

La unuo en la tabelo estas `MiB/s`; ju pli granda, des pli bona:

| Ŝarĝo               | Trairpovo |
| --------------- | -----: |
| Ripeta SGR          |    1039.1 |
| Pura ASCII          |     700.3 |
| Miksita ANSI/UTF-8  |     673.0 |
| Ruluma ekranplenigo |     507.5 |
| Pura CJK            |     315.8 |
| Miksita CJK         |     206.3 |

Kodado de diferencoj 19.7 µs, malkodado de diferencoj 30.4 µs, ANSI-bildigo 27.5 µs, antaŭdiro de klavopremoj 44.2 ns.
