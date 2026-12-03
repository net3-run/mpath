Microbenchmark Criterion local（Apple M2 Max（12 núcleos，64 GiB），macOS arm64，`rustc 1.102.0-nightly`）。Vazão de parsing de VT para tela 200×60：

![bbb-term Vazão de parsing do terminal por carga](https://x-0.kdns.fr/ERAnyL_rOVkRnOrk8yg-M2f461V94WPcdIP_6dHB46g)

Unidade na tabela: `MiB/s`; quanto maior, melhor:

| Carga            |  Vazão |
| --------------- | -----: |
| SGR repetido     | 1039.1 |
| ASCII puro       |  700.3 |
| ANSI/UTF-8 misto |  673.0 |
| Rolagem de tela  |  507.5 |
| CJK puro         |  315.8 |
| CJK misto        |  206.3 |

Codificação diferencial 19.7 µs, decodificação diferencial 30.4 µs, renderização ANSI 27.5 µs, previsão de tecla 44.2 ns.
