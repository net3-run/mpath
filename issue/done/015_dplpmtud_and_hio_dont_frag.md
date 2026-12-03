# Issue 015: SOTA DPLPMTUD & `hio` Don't-Fragment Optimization

状态：Done（`hio` 已合入 `189b0d46`，`mpath` 全量测试、Clippy 与空闲微基准验证通过）

## 背景与问题

对比 `noq`、`tquic`、`picoquic`、`xquic` 与 RFC 8899/9000 DPLPMTUD 实践，原实现与底层 `hio` 存在以下改进空间：

1. **Linux IPv6 缺少 `IPV6_DONTFRAG = 1`**：`hio_posix/src/net.rs::apply_dont_frag` 对 IPv6 仅设置了 `IPV6_MTU_DISCOVER = IPV6_PMTUDISC_PROBE`，在 Linux `ip6_output.c` 下内核仍可能在本地切片而不返回 `EMSGSIZE`；且未向外暴露 DF 能力查询接口。
2. **未拦截 `EMSGSIZE` 0-RTT 缩窄上界**：底层 `sendto` / `send_to` 返回 `EMSGSIZE` 时直接当作致命 TX 错误清空发送队列，未喂给 `PmtudState`，探测被迫等待 `3 * 500ms = 1.5s` 超时。
3. **无 DF 能力校验与 `IPv4`/`IPv6` 差异化上限**：无法阻止未启用 DF 的 socket 盲目上探；IPv4（`1472 = 1500 - 20 - 8`）与 IPv6（`1452 = 1500 - 40 - 8`）共用 `1452` 且未支持 Jumbo 配置。
4. **按地址族区分初始包预算与安全下限**：经 `mpath-sim` A/B 实测对照（IPv4 若从 1200 起步会在令牌桶限速链路导致 `isp_policer_70mbps` 重传恶化至 `rtx=2185`），最终保留 IPv4 UDP 默认 `MTU_BASE = 1340`（上限 `MTU_MAX_V4 = 1472`），IPv6 UDP 从安全值 `MTU_MIN = 1200` 起步并借助 1-RTT 探测跃升至 `MTU_MAX_V6 = 1452`，Jumbo 配置上限 `MTU_HARD_MAX = 8972`；声明 `RELIABLE_STREAM` 的 TCP 路径保持 `mtu_hint` 不降夹。
5. **阶梯台地与早停步长**：增加常见链路台地 `[1452, 1380, 1280]` 与 `MIN_STEP = 16` 早停，并依据 `3 * srtt`（`100ms..=1000ms`）自适应探测超时。
6. **区分纯大包黑洞与通用拥塞丢包**：零分配追踪大包（`> 1200B`）与小包（`<= 1200B`）的确认/丢包情况：仅小包通过且连续 3 次以上大包丢失立即触发退避，小包同样丢失则取消黑洞误判；退避冷却按 `3s -> 8s -> 15s -> 30s` 指数拉长。

## 改造清单

- `/home/winix/rs/io/hio`:
  - `hio_posix/src/net.rs`：Linux IPv6 增加 `IPV6_DONTFRAG = 1`，新增 `is_dont_frag(fd, domain)`。
  - `hio_trait/src/udp.rs`、`hio_udp/src/sock.rs` 与各驱动（`hio_uring`, `hio_epoll`, `hio_mac`, `hio_linux`, `hio_win`, `hio_mock`）：暴露 `dont_frag_ok() -> bool`。
- `/home/winix/rs/net/mpath`:
  - `mpath-link/src/addr.rs`：新增 `LinkCaps::MAY_FRAGMENT`。
  - `mpath-hio/src/{udp,driver}.rs`：检测 `!sock.dont_frag_ok()` 标记 `MAY_FRAGMENT`；按 IPv4 `1472` / IPv6 `1452` 广告 MTU；捕获 TX `EMSGSIZE` 触发 `session.on_path_emsgsize()` 并移除 `MsgTooLarge` 致命丢队列逻辑。
  - `mpath-core/src/{config,lib,path/pmtud,path/mod,path/ack,session/*}.rs`：实现上述零分配 DPLPMTUD 状态机、家庭区分上限、阶梯台地、RTT 自适应重试与混合流黑洞检测，并在 `mpath-core/tests/suite/pmtud.rs` 与 `alloc.rs` 全面验证。

## 验证结果

- `hio`（commit `189b0d46`）：`cargo check -p hio_posix --no-default-features --features net` 通过，`./sh/clippy.sh` 零警告，`./test.sh` `1297 passed, 2 skipped`（含 `dont_frag_ok_reports_kernel_state`）。
- `mpath`：`./sh/clippy.sh` 零警告，`./test.sh` `216 passed, 2 skipped`（含 `mpath-core/tests/suite/pmtud.rs` 新增 5 项 DPLPMTUD 测试与 `alloc.rs` 零分配校验）。
- `core_hotpath` 空闲微基准：`wire/ack_frame_encode_decode` `48.524 ns`、`wire/data_header_encode_decode` `44.316 ns` (`27.320 GiB/s`, `+9.98%`)、`session/tx_rx_loopback_1k_pkts` `1.1066 ms` (`+25.06%`)、`session_4path_loss/tx_rx_4path_5pct_loss_sack` `1.7113 ms`、`reassemble/reassemble_1mib_block_ooo` `113.02 µs`。
