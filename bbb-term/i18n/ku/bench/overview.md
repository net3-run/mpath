Benchmarka mîkro ya Criterion a yek-makîneyî (Apple M2 Max (12 navok, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Berhema analîza VT ya ekrana 200×60:

![Berhema analîza termînala bbb-term li gorî barkêşan](https://x-0.kdns.fr/ERAnyL_rOVkRnOrk8yg-M2f461V94WPcdIP_6dHB46g)

Yekeya di tabloyê de `MiB/s` ye, her ku mezintir be çêtir e:

| Barkêş                 | Berhem |
| --------------- | -----: |
| SGR ya dubare          | 1039.1 |
| ASCII ya saf           |  700.3 |
| ANSI/UTF-8 ya tevlihev |  673.0 |
| Şemitîna berdewam      |  507.5 |
| CJK ya saf             |  315.8 |
| CJK ya tevlihev        |  206.3 |

Kodkirina cudahiyê 19.7 µs, dekodkirina cudahiyê 30.4 µs, nîgarkirina ANSI 27.5 µs, pêşbîniya bişkokan 44.2 ns.
