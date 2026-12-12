[![license](https://img.shields.io/badge/license-MulanPSL--2.0-blue.svg)](https://license.coscl.org.cn/MulanPSL2)

# 双栈公网地址与网络拓扑探测

`mpath-pubip` 为多路径 NAT 穿透提供异步双栈公网 IPv4 / IPv6 探测、多源 STUN 行为分类、BitTorrent IPv6 Mainline DHT 冷启动和跨平台断线重连监听。

它把物理网口公网地址、覆盖网络虚拟地址与局域网私网地址分开：公网发现由多个不同 ASN 的提供方按法定人数共识投票，避免单个节点伪造；覆盖网自动识别 Tailscale / WireGuard / ZeroTier，并排除 `docker`、`clash` 与 `198.18.0.0/15`。

- [使用与接口](#使用与接口)
  - [`PubIpService`](#pubipservice)
  - [`DhtProber` 与镜像冷启动](#dhtprober-与镜像冷启动)
  - [快照读取与跨核复制](#快照读取与跨核复制)
- [特性开关](#特性开关)

## 使用与接口

```rust
use std::time::Duration;

use aok::{OK, Void};
use hio::Runtime;
use mpath_pubip::{PubIpCfg, PubIpService, clear_default, install_default};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // 启动后台公网地址与系统网络变化监听服务
    let svc = PubIpService::start(PubIpCfg::default());
    install_default(svc.clone());
    // 等待首次双栈 STUN 与 BT DHT 探测达成法定人数共识
    let snap = svc.wait_ready(Duration::from_secs(3)).await?;
    println!(
      "v4={:?} ({:?}) v6={:?} ({:?})",
      snap.v4, snap.nat_v4, snap.v6, snap.nat_v6
    );
    clear_default();
    OK
  })
}
```

### `PubIpService`

运行在 `hio` 事件循环中的双栈探测与保活服务：

- IPv4 与 IPv6 各自并发探测，单栈不可用时互不阻塞；
- 基于 EWMA RTT 与指数冷却的对冲竞速器，按提供方分组投票（`ConsensusTally`）；
- 集成 `PlatformNetMonitor`（Linux `AF_NETLINK`、macOS `PF_ROUTE` 及跨平台轮询回退），网口或路由变化后经防抖窗口触发刷新。

### `DhtProber` 与镜像冷启动

经 [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) 优先查询阿里、腾讯等 DoH 的 BitTorrent 根节点 AAAA 记录，并发送带 `"want": ["n4", "n6"]` 的 BEP 32 / BEP 42 请求。必要时拉取清华 TUNA、中科大镜像的 Ubuntu 官方 `.torrent`，通过 IPv6 Tracker 与 BT `PORT` 报文冷启动本土低延迟 DHT 网络。

### 快照读取与跨核复制

`current` 提供线程局部、零分配的最新快照读取。

`replica_channel()` 创建 SPSC 通道；`add_replica_tx(tx)` 把发送端挂到服务，并立即推一份当前快照。`spawn_replica_listener(rx)` 在 worker 核启动镜像监听器，不依赖互斥锁或原子变量即可共享公网端点。

`trigger_refresh()` 请求后台立即发起一次探测。

## 特性开关

默认不启用重型依赖，`bbb` 与核心 `msync` 因此保持无 TLS 体积：

- `doh`：RFC 8484 DoH 解析，引入 [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) 与 `hio` 的 TLS/请求栈；
- `dht`：BitTorrent Mainline DHT 编解码，配合 `doh` 可在线探测；
- `mirror`：IPv6 DHT 镜像冷启动，隐含 `doh` 与 `dht`；
- `netmon`：Linux `AF_NETLINK` / macOS `PF_ROUTE` 原生网络事件监听，未启用时回退轮询；
- `full`：以上全部。

STUN 反射、本地网卡扫描、共识投票与配置类型始终可用。

