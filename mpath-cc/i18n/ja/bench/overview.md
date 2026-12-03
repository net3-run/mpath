単一マシン Criterion マイクロベンチマーク（Apple M2 Max（12コア、64 GiB）、macOS arm64、`rustc 1.102.0-nightly`）。各サンプルが ACK キューイング1回、送信決定1回、送信タイムスタンプ1回を完了する：

![mpath-cc の各拥塞モードにおける1回あたりの判定時間](https://x-0.kdns.fr/sHyMUW05cTAVDiFjyR1H-v_UMCmRxuOOM7Wb8cdouzk)

表内の単位は `ns/op`、小さいほど良い：

| モード    | 平均 |
| --------- | ---: |
| Highspeed | 83.1 |
| Smooth    | 54.5 |
| Balanced  | 45.2 |
