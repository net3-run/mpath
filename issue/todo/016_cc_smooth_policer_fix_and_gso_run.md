# Issue 016: 修复 `Smooth` 拥塞模式失效、`Highspeed` Policer 解锁死代码与 GSO 等长合包优化

状态：Todo
优先级：P0

## 背景与根因

1. **`--cc smooth` 对前台数据流完全失效（`mpath-core/src/session/mod.rs:745-753`）**
   - `MpSession::set_congestion_mode` 使用 `let lane_idx = usize::from(mode == CongestionMode::Smooth);` 仅切换 `lane[1]`，导致 `StreamClass::Highspeed` 使用的 `lane[0]` 仍停留在 `Highspeed`。
   - 修复：在 `MpSession` 记录全局覆盖 `cc_mode: Option<CongestionMode>`，切换到非 reliable 路径的双通道，并在 `add_path_with_meta` 为新扩展/热加路径同步生效。
2. **`HighspeedState::release_lock` 提前清零 `pre_lt_bw` 导致解锁步长与倍率失效（`mpath-cc/src/algo/highspeed/window.rs:491,501,508`）**
   - 第 491 行先执行 `self.pre_lt_bw = 0;`，导致第 501、508 行的 `self.pre_lt_bw` 判断永远为 false。
3. **跨洋浅队列 ISP Policer 自放大丢包（`local->sea` 28%–52% 丢包主因）**
   - `Highspeed` `Startup` 要求 `q_delay > min_rtt / 2`（跨洋链路高达 75–100 ms），浅队列令牌桶不堆队列直接丢包；同时 `random_loss_ppm` 按 `bw / (1 - loss)` 在未锁定 policer 时反向提速最高 +25%，造成越丢包越加速的恶性正反馈。
   - 需在 `mpath-sim` 全量仿真矩阵（`isp_policer_70mbps`、`cross_pacific_policed_lossy_wan`、随机丢包 2%/5%/10%、Bufferbloat、BDP 爬坡）下验证降低重传并保持随机丢包吞吐。
4. **保持 GSO 连续等长发送区间**
   - `mpath-core/src/session/tx_data.rs:574-586` 在有持续全 MTU 积压的 GSO 路径上避免向中间满包捎带 ACK（改为尾包捎带或独立 ACK），并放宽 `CoreState::bucket_cap` 高速上限至 `64 KiB`。

## 验收标准

- `mpath-core/tests/` 与 `mpath-cc/tests/` 新增 `set_congestion_mode(Smooth)`、新路径继承与 `release_lock` 回归测试。
- `./test.sh` 与 `./sh/clippy.sh` 零警告通过，`mpath-sim` policer 场景重传率明显下降且随机丢包与高 BDP 场景不退化。
