# 多路徑擁塞控制

為每條邏輯路徑提供無 I/O、無分配、無 trait 物件的擁塞控制：輸入確認、丟包與超時樣本，輸出窗口、pacing 與發送決定。時間由呼叫方傳入 `Instant`，控制器不啟動計時器。

同一連線的多條路徑各持獨立實例。四種演算法用 `match` 靜態分派，執行中可原地切換並繼承窗口、RTT、在途位元組與 pacing 狀態。

## 效能對比

${ ./bench/overview.md }

## 使用與介面

```rust
//! 示範提交確認與丟包樣本、消費發送決定並原地切換擁塞控制模式。

use std::time::{Duration, Instant};

use mpath_cc::{AckSample, Congestion, CongestionConfig, CongestionMode, LossSample};

fn main() {
  let cfg = CongestionConfig::default();
  let now = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, now);

  // 傳輸層上報一次路徑確認樣本
  cc.on_ack(AckSample {
    now,
    pkt_num: 1,
    acked_byte: 1_200,
    rtt: Duration::from_millis(20),
    ack_delay: Duration::ZERO,
    delivered: 1_200,
    delivered_time: now,
  });

  // 排程器查詢目前是否可發送及單批突發上限
  let decision = cc.decision(now + Duration::from_millis(20));
  if decision.can_send {
    cc.on_sent(u64::from(decision.burst_byte_max));
  }

  // 執行中原地切換模式，保留窗口、RTT、在途位元組與 pacing 狀態
  let balanced = cc.switch_mode(CongestionMode::Balanced, now + Duration::from_millis(40));
  assert_eq!(balanced.to, CongestionMode::Balanced);

  // 發生丟包事件使 Balanced 窗口退讓
  cc.on_loss(LossSample {
    now: now + Duration::from_millis(60),
    pkt_num: 2,
    lost_byte: 1_200,
    persistent: false,
  });

  // 再次切換時繼承縮減後的窗口，而非重新慢啟動
  let smooth = cc.switch_mode(CongestionMode::Smooth, now + Duration::from_millis(80));
  assert_eq!(smooth.to, CongestionMode::Smooth);
  assert_eq!(cc.snapshot().cwnd, smooth.cwnd);
}
```

### 建構與切換

`Congestion::new(mode, cfg, now)` 建立指定模式的控制器，`with_default(cfg, now)` 使用 `Highspeed`，`new_with_tuning` 額外指定高速引擎參數，`from_core` 從既有 `CoreState` 恢復。

`switch_mode(mode, now)` 原地替換演算法並回傳 `SwitchEvent`，其中包含舊模式、新模式與繼承的 `cwnd`、`ssthresh`、`srtt`、`min_rtt`、`inflight`、`pacing_rate`。

`mode`、`cfg`、`tuning` / `set_tuning`、`core_ref` / `into_core` 用於查詢或遷移內部狀態。

### 事件輸入

`AckSample` 的欄位包括 `now`、`pkt_num`、`acked_byte`、`rtt`、`ack_delay`、`delivered` 與 `delivered_time`；`ack_delay` 會從排隊延遲中扣除。`on_ack` 提交單次確認，`on_ack_with` / `on_ack_rate` 可附帶額外速率樣本。

`LossSample` 的 `persistent` 表示一個恢復輪次仍未修復。`on_loss` 提交丟包，`on_loss_detail(sample, repeat_loss)` 用 `repeat_loss` 標記重傳封包再次遺失（LADR）；恢復冷卻期內的重複丟包不會重複減窗。

`on_timeout(now)` 清空在途位元組、窗口降到下限並重新探測。`on_ecn_ce(now)` / `on_ecn_ce_cnt(now, cnt)` 處理 ECN 擁塞標記，`refund_spurious_loss(byte)` 歸還誤判丟包。

### 發送登記與查詢

`on_sent(byte)` 登記交給網卡的位元組數；`on_sent_at(byte, now)` 同時記錄發送時刻，供 pacing 計算；`on_overhead_at` 登記含頭開銷的發送量。

`decision(now)` 回傳 `SendDecision`：

- `can_send`：在途位元組是否小於窗口。
- `pacing_delay`：距下一次 pacing 時間窗開啟還需等待多久。
- `cwnd`、`inflight`：目前窗口與在途位元組。
- `burst_byte_max`：單次突發上限，取 `min(配置上限, cwnd)`；`Smooth` 再收緊到 8 KiB。呼叫方仍需與路徑 MTU 和發送佇列餘量取最小值。

`pto()` 回傳重傳超時估計，無樣本時為一秒；`pacing_wait_for(byte, now)` 回傳發送指定位元組數需等待的時間。

`snapshot()` 回傳 `CongestionSnapshot`，含 `mode`、`cwnd`、`ssthresh`、`srtt`、`min_rtt`、`inflight`、`pacing_rate`、`queue_delay`、`loss_ppm` 與 `state`。`cwnd`、`ssthresh`、`srtt`、`min_rtt`、`inflight`、`pacing_rate`、`state`、`loss_ppm` 提供快捷存取。

### 模式

| 模式        | 思路                                                          | 用途                 |
| ----------- | ------------------------------------------------------------- | -------------------- |
| `Highspeed` | 估計頻寬與最小 RTT，按 ProbeBw 輪轉並做 ProbeRtt 降窗探測     | 大檔案、備份         |
| `Smooth`    | 以排隊延遲逼近目標值，週期性刷新基線 RTT                      | 背景更新、影片、遊戲 |
| `Balanced`  | 慢啟動、三次方增長、RFC 9438 丟包退讓（beta = 0.7）與恢復冷卻 | 預設通用             |
| `Fixed`     | 固定窗口與固定 pacing 速率                                    | 受限鏈路、確定性測試 |

`Highspeed` 結合交付頻寬、排隊延遲梯度與丟包斜率調整 pacing。排隊延遲低於 10 ms 且不上升時按隨機丟包處理：窗口不動，pacing 補償到 `頻寬 / (1 - 丟包率)`，上限 +25%，真正遺失由選擇性重傳補齊。識別到 ISP 令牌桶裁切後鎖定實測速率，限速解除時按 `2x → 4x → 8x` 階梯探測。

`Smooth` 的排隊延遲為 `rtt - min_rtt - ack_delay`，未超標且丟包未惡化時跳過減半；基線 RTT 在 60 秒窗口後刷新。單次突發上限固定為 8 KiB。

`Fixed` 忽略確認與丟包對窗口的影響，只更新統計；新建實例使用設定中的固定速率，執行中切入時沿用目前 pacing 速率。

### 設定

| 欄位                 | 預設值        | 含義                          |
| -------------------- | ----------- | ----------------------------- |
| `initial_cwnd`       | 12 000 位元組 | 初始窗口                      |
| `min_cwnd`           | 2 400 位元組  | 窗口下限                      |
| `max_cwnd`           | 64 MiB        | 窗口上限                      |
| `pacing_gain_ppm`    | 1 000 000     | pacing 增益，百萬分之一為單位 |
| `burst_byte_max`     | 64 KiB        | 單次突發上限                  |
| `target_queue_delay` | 10 ms         | `Smooth` 的目標排隊延遲       |

`Fixed` 模式下 `pacing_gain_ppm` 表示固定 pacing 速率，單位為位元組每秒，而不是增益。`sanitized()` 會把窗口與目標延遲夾到合理範圍。

### 編解碼與數值工具

`CongestionConfig`、`CongestionMode`、`CongestionState` 與 `CongestionSnapshot` 實現 [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) 的 `Encode` 與 `Decode`。`Duration` 編碼為微秒 `u64`，模式與狀態編碼為 `u8`；未定義的列舉值回傳錯誤。`SendDecision` 與 `HighspeedTuning` 只在本地使用，不進入線格式。

`num` 模組提供 `mul_div`、`mul_div_ppm`、`mul_div_ns`、`byte_per_sec`，用 64 位定點運算避免軟體 128 位除法；`time` 模組提供 `micro`；`MinMax` 是 O(1) 滑動窗口極值過濾器。需要自行估算交付頻寬時，可直接使用 `DeliveryRateEstimator` 與 `RateSample`、`PktRateState`。

## 效能評測明細

${ ./bench/detail.md }
