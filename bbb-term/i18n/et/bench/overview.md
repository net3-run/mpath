Criterioni mikrotest ühel masinal (Apple M2 Max (12 tuuma, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). VT-parsimise läbilaskevõime 200×60 ekraanil:

![bbb-termi terminali parsimise läbilaskevõime eri koormuste korral](https://x-0.kdns.fr/ERAnyL_rOVkRnOrk8yg-M2f461V94WPcdIP_6dHB46g)

Tabeli ühik on `MiB/s`; mida suurem, seda parem:

| Koormus            | Läbilaskevõime |
| --------------- | -----: |
| Korduv SGR         |         1039.1 |
| Puhas ASCII        |          700.3 |
| Segatud ANSI/UTF-8 |          673.0 |
| Ekraani kerimine   |          507.5 |
| Puhas CJK          |          315.8 |
| Segatud CJK        |          206.3 |

Erinevuste kodeerimine 19.7 µs, erinevuste dekodeerimine 30.4 µs, ANSI renderdamine 27.5 µs, klahvivajutuste ennustamine 44.2 ns.
