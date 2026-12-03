評価日時：2026-12-01；Apple M2 Max（12 コア、64 GiB）、macOS arm64、`rustc 1.102.0-nightly`。

### モード別所要時間

表内の単位は `ns/op`、小さいほど良い。

| モード    | 平均値 |
| --------- | ---: |
| Highspeed |   83.1 |
| Smooth    |   54.5 |
| Balanced  |   45.2 |

### 評価方法

各モードとも、まず 200 パケット、40 ms RTT、1200 バイトのペイロードでウォームアップして定常状態にした後、ACK 1 回、`decision` 1 回、`on_sent_at` 1 回を計測する。3 つのモードは同一の入力セットを共用し、経路状態やサンプル順序によるバイアスを避ける。

### 再現

```sh
cargo bench -p mpath-cc --bench cc_hotpath
```
