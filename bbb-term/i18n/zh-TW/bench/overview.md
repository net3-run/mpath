單機 Criterion 微基準（Apple M2 Max（12 核，64 GiB），macOS arm64，`rustc 1.102.0-nightly`）。200×60 螢幕的 VT 解析吞吐：

![bbb-term 終端解析各負載吞吐](https://x-0.kdns.fr/ERAnyL_rOVkRnOrk8yg-M2f461V94WPcdIP_6dHB46g)

表內單位 `MiB/s`，越大越好：

| 負載            |   吞吐 |
| --------------- | -----: |
| 重複 SGR        | 1039.1 |
| 純 ASCII        |  700.3 |
| 混合 ANSI/UTF-8 |  673.0 |
| 捲動刷屏        |  507.5 |
| 純 CJK          |  315.8 |
| CJK 混合        |  206.3 |

差異編碼 19.7 µs，差異解碼 30.4 µs，ANSI 算繪 27.5 µs，按鍵預測 44.2 ns。
