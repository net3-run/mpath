# 008 移植 EasyTier 打洞策略与 `~/.config/action` 全服务器两两实测矩阵

状态：Done（5 节点双向 **20/20 UDP 打洞 100% 成功**，TCP 回退 **13/20 成功**，全流程前后均验证 `CLEAN_OK`）
前置依赖：`003`
参考代码：`../easytier`（`easytier-core/src/connectivity/`）

## 已落地代码改动

1. **真实 STUN / NAT 画像采集与公网 IP / 覆盖网 / IPv6 四通道打洞**（`mpath-pubip`、`mpath-nat`、`mpath-punch`、`msync/src/bootstrap.rs`）：
   - 并行多 STUN 分类 + DoH / BT IPv6 DHT 发现 + 全网卡 IPv4/IPv6/Tailscale Overlay 采集，消除单地址与硬编码 `FullCone` 假定。
   - `QioPunchHost` 暴露反射公网地址与基于 `qio` `SockOpt` 的 `set_ttl`。
2. **`mpath-nat` 无 `CHANGE-REQUEST` 依赖分类**：
   - 支持 ≥2 STUN 对照分类、`65535 -> 1024` 回绕感知 `EasySym` 步长推断与抗噪声分类。
3. **`mpath-punch` EasyTier 对齐升级**：
   - 修复双向 `Ping->Pong` 确认防半开竞态；实现 `SymToCone` 84 socket 阵列 + O(1) LCG `PortSpray`（600–800 喷射）、`BothEasySym` 25 socket 单一预测目标与 TCP `SO_REUSEADDR`/`SO_REUSEPORT` 同时打开；V4/V6 双栈独立 socket 竞争与 4 通道 `DualStackProfile` 动态热加。
4. **`msync/bench/natMatrix.js` 自动化两两矩阵与前后置清理**：
   - 从 `~/.config/action/host.js` 加载可达主机并自动派生 musl 交叉目标（`x86_64-unknown-linux-musl` / `aarch64-unknown-linux-musl`），前置清场与 `finally` 无条件回收进程/临时目录并断言 `CLEAN_OK`。

## 实测节点 NAT 画像（`msync probe --json`）

注：`6t` SSH 连接超时（不可达），`m2`/`winyx`/`warm` 为离线/桌面交互节点；对其余 5 个可达 Linux 节点（`local`、`c1`、`c2`、`n1`、`sea`）完成全向实测。

| 节点    |      NAT v4      |     NAT v6     | 公网 v4         | 公网 v6                                  | LAN v4                              | Overlay v4       | Overlay v6                                         |
| :------ | :--------------: | :------------: | :-------------- | :--------------------------------------- | :---------------------------------- | :--------------- | :------------------------------------------------- |
| `local` | `PortRestricted` | `OpenInternet` | `183.23.108.18` | `240e:3bc:3028:5a90:39ad:674f:a08d:c37c` | `10.189.215.100`<br>`192.168.1.140` | `100.112.231.71` | `fd7a:115c:a1e0::a528:e749`<br>`fdfe:dcba:9876::1` |
| `c1`    | `PortRestricted` | `OpenInternet` | `66.94.126.189` | `2605:a141:2288:4651::1`                 | -                                   | `100.64.1.1`     | `fd7a:115c:a1e0::bc3b:835d`                        |
| `c2`    | `PortRestricted` | `OpenInternet` | `154.53.62.227` | `2605:a141:2288:4653::1`                 | -                                   | `100.64.1.2`     | `fd7a:115c:a1e0::9f3b:a50d`                        |
| `n1`    |   `Restricted`   | `OpenInternet` | `152.53.83.242` | `2a0a:4cc0:2000:34aa::1`                 | -                                   | `100.105.13.82`  | `fd7a:115c:a1e0::6d36:d52`                         |
| `sea`   |   `Restricted`   | `OpenInternet` | `39.99.138.87`  | `2408:4001:24c:3c01:bd6b:f5a5:e0a0:ee48` | `172.26.192.29`                     | -                | -                                                  |

## 全向两两 P2P 打洞实测矩阵（`bun msync/bench/natMatrix.js`）

每条方向均经 `MPCTL1` stdio 桥接运行真实 P2P UDP 打洞 + `--tcp-only` 对照，并校验 64 KiB 随机载荷 SHA-256 一致性：

| 方向         | UDP 打洞 |     耗时 | TCP 回退 |     耗时 |
| :----------- | :------: | -------: | :------: | -------: |
| `local->c1`  |    OK    | 12678 ms |   FAIL   |     FAIL |
| `local->c2`  |    OK    | 16529 ms |   FAIL   |     FAIL |
| `local->n1`  |    OK    | 14734 ms |    OK    | 12981 ms |
| `local->sea` |    OK    |  2037 ms |    OK    |  1259 ms |
| `c1->local`  |    OK    |  7941 ms |   FAIL   |     FAIL |
| `c1->c2`     |    OK    | 12026 ms |    OK    | 15898 ms |
| `c1->n1`     |    OK    | 11716 ms |    OK    |  9932 ms |
| `c1->sea`    |    OK    | 10087 ms |    OK    |  7511 ms |
| `c2->local`  |    OK    | 11888 ms |   FAIL   |     FAIL |
| `c2->c1`     |    OK    |  7427 ms |    OK    | 12991 ms |
| `c2->n1`     |    OK    | 12193 ms |    OK    |  7266 ms |
| `c2->sea`    |    OK    |  7068 ms |    OK    |  8486 ms |
| `n1->local`  |    OK    |  8716 ms |   FAIL   |     FAIL |
| `n1->c1`     |    OK    | 12506 ms |    OK    | 19216 ms |
| `n1->c2`     |    OK    | 15249 ms |   FAIL   |     FAIL |
| `n1->sea`    |    OK    | 11235 ms |    OK    | 14455 ms |
| `sea->local` |    OK    |  1738 ms |   FAIL   |     FAIL |
| `sea->c1`    |    OK    |  7591 ms |    OK    | 11776 ms |
| `sea->c2`    |    OK    |  8052 ms |    OK    | 12741 ms |
| `sea->n1`    |    OK    | 10221 ms |    OK    |  7846 ms |

- **UDP 打洞总成功率**：**20/20 (100.0%)**；`local<->sea` 最快 **1.74–2.04 s**，跨洲 `c1`/`c2`/`n1`/`sea` 约 **7.0–16.5 s** 完成多路聚合打洞与 SHA-256 传输验证。
- **TCP 回退成功率**：**13/20 (65.0%)**（注：`local` 侧出/入家用 `PortRestricted` NAT 与个别防火墙方向限制 TCP 同时打开，而 UDP 仍 100% 穿透）。
- **清理断言**：测试启动前与退出后均于全部 5 台节点打印 `[clean] <host> CLEAN_OK`。
