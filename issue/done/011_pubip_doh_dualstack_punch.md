# 011：双栈公网 IP 发现、多源 DoH、BT IPv6 DHT 冷启动与并发双栈热加打洞

- 状态：**Done**
- 关联模块：`mpath-doh`、`mpath-pubip`、`mpath-punch`、`mpath-qio`、`msync`

## 核心设计与实现

1. **多源防投毒 DoH 解析器（`mpath-doh`）**
   - 内置国内外高频节点的静态引导 IP（AliDNS v4/v6、DNSPod v4、360 v4、Cloudflare v4/v6、Google v4/v6、Quad9 v4/v6），直接基于 `qio::req::Client` 发 RFC 8484 Wire POST，不依赖明文系统 DNS。
   - 按 `CN` 优先级 + EWMA RTT + 指数退避冷却做波次对冲竞速（波次 0 自动保证不同 ASN/地区异构性），保留权威 `NxDomain` 语义，并过滤 `100.64.0.0/10`、`198.18.0.0/15`、`2001::/32`、`2a03:2880::/32`（非 Meta 域名）、`31.13.64.0/18`（非 Meta 域名）等常见 DNS 投毒黑洞与非公网地址。
2. **双栈公网 IP、BT IPv6 Mainline DHT 与系统事件监听（`mpath-pubip`）**
   - 严格过滤 `tailscale0`、`utun*`、`docker*`、`br-*`、`veth*`、`tun*` 与 CGNAT（`100.64.0.0/10`）、ULA（`fd7a:115c:a1e0::/48` 等），仅采集真实公网 IPv4 / IPv6。
   - IPv4 与 IPv6 通道解耦并发探测，支持国内低延迟 STUN（如 `stun.chat.bilibili.com`、`stun.hitv.com`、`stun.225284.xyz`、`stun-v6.easytier.cn`）+ DoH TXT 动态扩展 + `ConsensusTally(2, 2)` 跨 ASN 群体法定人数防篡改。
   - 实现 BEP 32（`"want": ["n4", "n6"]`）+ BEP 42（`"ip"` 反射）Mainline DHT 探测与清华 TUNA / 中科大源 Ubuntu 官方种子冷启动，连接国内 `2408:`/`2409:`/`240e:` 节点通过 BT `PORT`（msg 9）快速切入本土 IPv6 DHT。
   - 设计跨平台 `NetChangeSource` 异步特征（Linux `AF_NETLINK` + `qio` `raw_fd_wait`、macOS `PF_ROUTE`、其余平台 `PollNetMonitor`），防抖收敛网络拓扑变更事件，结合 `thread_local!` 缓存与 Core 0 -> 工作核 `qio::chan::spsc` 无锁快照复制（零 `Arc`/零原子变量）。
3. **双栈并发打洞与会话运行中热加路径（`mpath-punch` / `mpath-qio` / `msync`）**
   - `mpath-qio` 将 `Core::link_li` 升级为 `RefCell<Vec<Rc<L>>>`，抽离 `spawn_rx_task` 并暴露 `QioMpConn::add_punched_path` / `QioMpPathAdder`，支持建联完成后零停顿热加入后到地址族的已穿透路径。
   - `mpath-punch` 新增 `DualStackProfile`、`MSG_DUAL_PROFILE`、`same_ip_family` 同族校验与 `build_family_dst_li`，强化 `Ping -> 3x Pong` 双向探测确认。
   - `msync/src/bootstrap.rs` 保留本地回环（`is_loopback`）零外网快路径；面对真实对端时并发绑定 UDPv4 + UDPv6 端口池并 STUN 反射外网端口，单次控制面交换 `DualStackProfile` 后并发竞速 V4/V6 打洞——任一族率先打通即刻启动 `QioMpConn`，另一族稍后打通时经 `QioMpPathAdder` 自动热加入同一多路径连接。

## 实测验证结果

- **工作区静检与单测**：
  - `cargo +nightly fmt --all && env -u RUSTC_WRAPPER ./sh/clippy.sh` 零警告通过（`clippy.toml` 零原子/零锁/零 `allow`）。
  - `env -u RUSTC_WRAPPER ./test.sh`：`174 tests run: 174 passed, 2 skipped`（跳过项为 `#[ignore]` 联网测试），包含新增动态热加路径（`qio_dynamic_hot_add_punched_path`）、`DualStackProfile` 与 `msync` 端到端回归测试。
- **本机联网实测（电信双栈 + Tailscale 共存环境）**：
  - `mpath-doh` `live_doh_resolve_dht_hosts`（2.62s）：成功双栈解析 `dht.libtorrent.org` 与 `dht.transmissionbt.com`，过滤 ISP `31.13.95.17` / `face:b00c` 投毒 IP，返回 `NxDomain`。
  - `mpath-pubip` `live_dual_stack_discovery`（0.15s）：确认 `v4 = 113.80.29.254`（`PortRestricted`）、`v6 = 240e:3bc:301f:6e50:8e17:dd2a:d744:dd86`（`OpenInternet`），完全排除 `tailscale0` / `utun`。
- **`ssh c1` 公网节点实测（`/tmp/mpath-pubip-test`，测试后已清理并确认 `CLEAN_OK`）**：
  - `mpath-doh` `live_doh_resolve_dht_hosts`（1.89s）：`alidns-v4` 68ms / `alidns-v6` 254ms，双栈解析全部通过。
  - `mpath-pubip` `live_dual_stack_discovery`（0.41s）：确认 `v4 = 66.94.126.189`（`PortRestricted`）、`v6 = 2605:a141:2288:4651::1`（`OpenInternet`），完全排除 `tailscale0`（`100.64.1.1` / `fd7a:115c:a1e0::bc3b:835d`）。
