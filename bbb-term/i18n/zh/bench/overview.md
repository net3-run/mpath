单机 Criterion 微基准（Apple M2 Max（12 核，64 GiB），macOS arm64，`rustc 1.102.0-nightly`）。200×60 屏幕的 VT 解析吞吐：

![bbb-term 终端解析各负载吞吐](https://x-0.kdns.fr/ERAnyL_rOVkRnOrk8yg-M2f461V94WPcdIP_6dHB46g)

表内单位 `MiB/s`，越大越好：

| 负载            |   吞吐 |
| --------------- | -----: |
| 重复 SGR        | 1039.1 |
| 纯 ASCII        |  700.3 |
| 混合 ANSI/UTF-8 |  673.0 |
| 滚动刷屏        |  507.5 |
| 纯 CJK          |  315.8 |
| CJK 混合        |  206.3 |

差异编码 19.7 µs，差异解码 30.4 µs，ANSI 渲染 27.5 µs，按键预测 44.2 ns。
