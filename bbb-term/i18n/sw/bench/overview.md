Kipimo kidogo cha Criterion kwenye kompyuta moja (Apple M2 Max (vini 12, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Kiwango cha usindikaji wa uchanganuzi wa VT kwa skrini ya 200×60:

![Kiwango cha usindikaji wa bbb-term katika kuchanganua terminali kwa mizigo mbalimbali](https://x-0.kdns.fr/ERAnyL_rOVkRnOrk8yg-M2f461V94WPcdIP_6dHB46g)

Kipimo katika jedwali ni `MiB/s`, thamani kubwa ni bora:

| Mzigo                        |  Uwezo |
| --------------- | -----: |
| SGR zinazorudiwa             | 1039.1 |
| ASCII pekee                  |  700.3 |
| Mchanganyiko wa ANSI/UTF-8   |  673.0 |
| Kusogeza na kusasisha skrini |  507.5 |
| CJK pekee                    |  315.8 |
| Mchanganyiko wa CJK          |  206.3 |

Usimbaji wa tofauti 19.7 µs, ufsimbuaji wa tofauti 30.4 µs, urendaji wa ANSI 27.5 µs, utabiri wa mapigo ya vibonye 44.2 ns.
