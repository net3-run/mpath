Micrométrica Criterion a unha soa máquina (Apple M2 Max (12 núcleos, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). A través da análise VT nun ecrán de 200×60:

![A través da análise do terminal bbb-term para cada carga](https://x-0.kdns.fr/ERAnyL_rOVkRnOrk8yg-M2f461V94WPcdIP_6dHB46g)

Unidades na táboa: `MiB/s`; canto maior, mellor:

| Carga                  | A través |
| --------------- | -----: |
| SGR repetida           |   1039.1 |
| ASCII puro             |    700.3 |
| ANSI/UTF-8 mesturados  |    673.0 |
| Roldamento de pantalla |    507.5 |
| CJK puro               |    315.8 |
| CJK mesturado          |    206.3 |

Codificación diferencial 19.7 µs, descodificación diferencial 30.4 µs, renderizado ANSI 27.5 µs, predición de tecla 44.2 ns.
