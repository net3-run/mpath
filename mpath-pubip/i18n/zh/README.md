# 双栈公网地址与网络拓扑探测库

`mpath-pubip` 为多路径 NAT 穿透提供全异步双栈公网 IPv4 / IPv6 探测、多源 STUN 行为分类、BitTorrent IPv6 Mainline DHT 冷启动以及跨平台系统断线重连监听能力。

程序将物理网口全局公网地址（`public_v4_li` / `public_v6_li`）、覆盖网络虚拟地址（`overlay_v4_li` / `overlay_v6_li`，覆盖 Tailscale / WireGuard / ZeroTier 且自动排除 `docker`/`clash`/`198.18.0.0/15`）与局域网私网地址严格隔离；公网发现采用多 ASN 群体法定人数共识防止单节点伪造，并由 Core 0 经单向无锁通道向工作核零开销复制快照。

## 使用与接口

```rust
use std::time::Duration;

use aok::{OK, Void};
use mpath_pubip::{PubIpCfg, PubIpService, clear_default, install_default};
use qio::Runtime;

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

运行在 `qio` 事件循环中的双栈探测与后台保活服务：

- IPv4 与 IPv6 通道完全解耦并发探测，单栈不可用时零阻塞；
- 基于 EWMA RTT 与指数冷却的对冲竞速器，按提供方分组投票（`ConsensusTally`）；
- 集成 `PlatformNetMonitor`（Linux `AF_NETLINK`、macOS `PF_ROUTE` 及跨平台轮询回退），网口或路由变化后经防抖窗口触发刷新。

### `DhtProber` 与镜像冷启动

通过 [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) 优先查询阿里/腾讯等 DoH 解析 BitTorrent 根节点的 AAAA 记录并发送带 `"want": ["n4", "n6"]` 的 BEP 32 / BEP 42 请求；必要时拉取清华 TUNA / 中科大镜像 Ubuntu 官方 `.torrent`，通过 IPv6 Tracker 与 BT `PORT` 报文冷启动本土低延迟 DHT 网络。

### `current` / `spawn_replica_listener`

提供线程局部零分配快照读取与跨核 SPSC 复制接口，不依赖互斥锁或原子变量即可实时共享最新公网端点。
