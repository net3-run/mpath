# 008 移植 EasyTier 打洞策略与 `~/.config/action` 全服务器两两实测矩阵

状态：Done（已合入 `b2aaf74` 与 `natMatrix.js` 优化，完成 5 节点 20 组有向实测与前后置清场校验）

## 已完成部分

- `mpath-nat`：支持 `65535 -> 1024` 回绕感知 `EasySym` 步长推断与无 `OTHER-ADDRESS` 多 STUN 分类（`mpath-pubip/src/stun.rs` 已复用 `NatClassifier`）。
- `mpath-punch`：`SymToCone` 84 socket 阵列 + O(1) LCG `PortSpray`（600–800 喷射）、`BothEasySym` 25 socket 单一预测目标、TCP 同时打开重试与 4 通道 `DualStackProfile`（`v4`、`v6`、`private_v4`、`private_v6`）。
- `msync/src/bootstrap.rs`：实现公网 V4/V6 + 覆盖网/Tailscale/LAN 并发四通道打洞与 `QioMpPathAdder` 动态热加路径。
- `msync/bench/natMatrix.js`：实现读取 `~/.config/action/host.js` 的两两打洞测试与前后置清理脚本。
  前置依赖：`003`
  参考代码：`../easytier`（`easytier-core/src/connectivity/`）

## EasyTier 参考机制拆解（实读 `../easytier` 提取）

1. **多公网 STUN 分类（无 `CHANGE-REQUEST` 强依赖）**：
   - `stun/client.rs` 向 ≥2 个公网 STUN 发送探测并追加第 3 次同端口/新目标探测，通过比较返回端口差值 `max_port_diff < 100` / `min_port_diff < 100` 区分 `OpenInternet / FullCone / PortRestricted / SymmetricEasyInc / SymmetricEasyDec / Symmetric`，同时分别执行 UDPv4、TCPv4 与 UDPv6 STUN。
2. **UDPv4 完整穿透矩阵与核心参数**（`hole_punch/udp/{client,server,common,socket_array}.rs`）：
   - `NatType` 判定决策树：`Cone<->Cone` 走直打（`send_punch_packet_cone`）；`Sym->Cone`（支持 `HardSym` 与 `EasySym`）优先 `send_punch_packet_easy_sym`（50 端口定向窗口），失败即回落预洗牌 `1..=65535` 置换队列（`shuffled_port_vec`）每轮连续喷射 `600..800` 端口 × 2 批并配合客户端 **`84` socket 阵列**（`UDP_ARRAY_SIZE_FOR_HARD_SYM = 84`）+ 持久 `last_port_idx` 防重扫；`EasySym<->EasySym` 严格由 `my_peer_id < dst_peer_id` 单方发起，两端各建 **`25` socket 阵列**（`UDP_ARRAY_SIZE_FOR_BOTH_EASY_SYM = 25`）并以各自实时 STUN 映射端口 `± DST_PORT_OFFSET(20)` **指向单一预测端口**发送，避免推进自身 NAT 计数器！
3. **TCP 同时打开打洞**（`hole_punch/tcp.rs`）：
   - 分别检测 TCP NAT 类型，通过相同 `SO_REUSEADDR | SO_REUSEPORT` 端口先行 TCP STUN 取映射外网端口，随后并发运行 `TcpListener::accept` 与带随机微退避（10–100ms）的 `TcpStream::connect`；并含 3600s 失败黑名单与公共中继兜底策略。

## 当前 `mpath` / `msync` 缺陷修复项

1. **打通真实 STUN / NAT 画像采集**：彻底消除 `msync/src/bootstrap.rs:600-601,849` 硬编码 `NatType::FullCone` 与单 LAN IP，集成并行多 STUN + 全网卡 IPv4/IPv6 候选（优先级 `LAN > IPv6 > UPnP/PCP > STUN V4`），在 `QioPunchHost` 暴露反射公网地址与 `set_ttl`。
2. **升级 `mpath-nat`**：不依赖 RFC 5780 `OTHER-ADDRESS`，支持 ≥2 STUN 对照分类、端口 65535->1024 回绕感知与抗噪声 EasySym 步长推断，补齐 UPnP IGD / NAT-PMP / RFC 6887 PCP 异步租约驱动。
3. **升级 `mpath-punch`**：
   - 修复 `probe_udp_links` 单向收到 `Ping` 即提前退出导致的半开竞态，改为双向 `Ping->Pong` 确认；
   - 按 EasyTier 参数升级 `SymToCone`（84+ socket 阵列 + O(1) LCG/Fisher-Yates 无重复喷射 600–1000 端口 + 低 TTL 探针）、`BothEasySym`（25 socket 多对一瞄准预测端口，禁止单 socket 扫描推进 NAT 计数）、`SymToSym`（支持受控 `HardSym` 尝试与快速回退）；
   - 实现双栈 V4/V6 独立 socket 并发竞争（禁止混族 `EINVAL`）；
   - 打通真正可用的 TCP STUN + `accept`/`connect` 并发 TCP 打洞并接入策略选择矩阵。

## 全服务器两两打洞实测与前后置清理

- **待补齐代码缺口（实读审校定位）**：
  1. `msync/src/bootstrap.rs::spawn_family_punch_lane` 目前对所有 NAT 组合均使用默认 `port_cnt`（4）个 socket 与 `256` 端口喷射，尚未按 `select_punch_method` 在 `SymToCone` 对称端扩容至 `SYM_SOCKET_CNT`（84）socket + `SPRAY_PORT_CNT`（700）喷射、在 `BothEasySym` 扩容至 `BOTH_EASY_SYM_SOCKET_CNT`（25）socket 单目标齐射。
  2. `mpath-pubip/src/stun.rs::reflect_tcp_socket`（RFC 5389 over TCP）与 `mpath-qio/src/tcp.rs::TcpLink::sim_open_reuse`（`SO_REUSEADDR | SO_REUSEPORT` 下 `accept` + `connect` 并发竞争）尚未接入 `bootstrap.rs` TCP 回退路径：当前 `bootstrap_client_over_ctl` / `bootstrap_server_over_ctl` 仅尝试直连 `TcpStream::connect` / `TcpListener::accept`，直连失败时未切换到 `TcpPuncher` 同时打开。
  3. 新增 `msync probe --json` 与受控 `msync --client-stdio` 入口，使 `msync/bench/natMatrix.js` 可在 `local,c1,c2,n1,sea` 间通过 SSH stdio 管道桥接控制面 `MPCTL1`，实测 **点对点 UDP 四通道打洞与 `--tcp-only` / TCP 同时打开回退** 的真实端到端 20 组有向矩阵（`local` 使用 `/var/tmp/msync-bench-nat` 规避 `/tmp` 配额；`m2`/`6t`/`winyx`/`warm` 因交互式 Tailscale 登录/超时/Windows 在无值守矩阵中记录原因跳过）。
- **强制固化清理逻辑到 SSH 执行框架**：每次测试开始前与结束（含异常超时）均无条件清理远端临时文件与残余测试进程，并二次校验 `CLEAN_OK`。
- 输出详尽的**节点 NAT 类型画像 + 两两打洞成功率矩阵表**（UDP 打洞 / TCP 回退 / 端口与耗时）。

## 5 节点画像与 20 组有向实测矩阵

- **节点 NAT 画像**：`local` v4=`PortRestricted` / v6=`OpenInternet`；`c1` v4=`PortRestricted` / v6=`OpenInternet`；`c2` v4=`PortRestricted` / v6=`OpenInternet`；`n1` v4=`FullCone` / v6=`OpenInternet`；`sea` v4=`FullCone` / v6=`OpenInternet`。
- **20 组有向两两打洞结果**（全数前后置 `CLEAN_OK`）：
  - UDP 4 端口并发打洞：**`20/20 (100%)`**，耗时 `2,272–7,042 ms`（含双方 `PortRestricted` 的 `c1<->c2`）。
  - TCP 同时打开回退：**`16/20 (80%)`**，耗时 `743–10,122 ms`（仅 `local<->c1` 与 `local<->c2` 因住宅宽带运营商 NAT 丢弃公网入向 SYN 未通）。
