シングルマシンでの Criterion マイクロベンチマーク（Apple M2 Max（12 コア、64 GiB）、macOS arm64、`rustc 1.102.0-nightly`）。200×60 画面の VT 解析スループット：

![bbb-term ターミナル解析の各負荷スループット](https://x-0.kdns.fr/ERAnyL_rOVkRnOrk8yg-M2f461V94WPcdIP_6dHB46g)

表中の単位 `MiB/s`、大きいほど良い：

| 負荷               | スループット |
| --------------- | -----: |
| SGR 繰り返し       |       1039.1 |
| ASCII のみ         |        700.3 |
| ANSI/UTF-8 混在    |        673.0 |
| スクロール連続出力 |        507.5 |
| CJK のみ           |        315.8 |
| CJK 混在           |        206.3 |

差分エンコード 19.7 µs、差分デコード 30.4 µs、ANSI レンダリング 27.5 µs、キー入力予測 44.2 ns。
