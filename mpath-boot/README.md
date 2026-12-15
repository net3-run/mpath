[![license](https://img.shields.io/badge/license-MulanPSL--2.0-blue.svg)](https://license.coscl.org.cn/MulanPSL2)

# 双栈打洞与多路径引导

`mpath-boot` 把多路径应用的建联流程抽成独立引导层：STUN 反射、公网与覆盖网/内网四通道并发打洞、UDP 竞速、TCP 同时打开以及断网换端口漫游，供 [msync](https://atomgit.com/net3/mpath/tree/main/msync) 与 [bbb](https://atomgit.com/net3/mpath/tree/main/bbb) 共用。

底层使用 [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)、[mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip)、[mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) 与 [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs)。

客户端按 RFC 8305 并发回退：UDP 打洞起跑 200 ms 后同时拨号全部 TCP 候选，先成功者胜出，UDP 被阻断时不再等满整个打洞窗口。候选画像先扫描本机接口，没有公网或 ULA IPv6 时跳过 v6 STUN。

- [使用与接口](#使用与接口)
  - [传输载体](#传输载体)
  - [端口池与候选画像](#端口池与候选画像)
  - [建联、复用与漫游](#建联复用与漫游)

## 使用与接口

```rust
//! 演示构造共享端口视图、双栈候选画像以及明文/混淆载体。

use std::net::{IpAddr, Ipv4Addr};

use hio::Runtime;
use mpath_boot::{
  BootPortSpec, CLIENT_GLARE_NONCE, ObfsCarrier, PlainCarrier, SharedBootPool, extract_tcp_addr_li,
  extract_udp_addr_li,
};
use mpath_obfs::ObfsKey;

fn main() -> aok::Result<()> {
  let rt = Runtime::new()?;
  rt.block_on(async {
    // 汇总共用的四轨 UDP 端口及 TCP 监听端口
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // 针对对端可见 IP 构建打洞候选画像，并提取 UDP/TCP 地址列表
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // 供后续建联选用的零配置明文或混淆载体
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### 传输载体

- `PlainCarrier`：直接使用 `HioLink` 的明文 UDP/TCP 传输。
- `ObfsCarrier`：为每条 UDP/TCP 子路径套用 `ObfsLink`，适配共享端口解复用。
- `AeadCarrier`：方向性 AES-256-GCM 载体，两套密钥调度只扩展一次并由 `Rc` 共享给全部打洞套接字。

### 端口池与候选画像

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`：绑定公网与覆盖网的 v4/v6 并发通道，并完成 STUN 反射。
- `SharedBootPool`：缓存守护进程的 STUN 映射、本地网卡视图与监听端口；`fetch_refresh` / `apply_refresh` 支持无锁后台增量刷新。
- 网关端口映射：启动即探测默认网关，按 RFC 6886 NAT-PMP / RFC 6887 PCP 申请 UDP/TCP 租约，后台按租期续约并在析构时释放。每次请求带短超时，无网关或 CI 环境不会阻塞引导。

### 建联、复用与漫游

- `boot_client_p2p` / `boot_server_p2p`：单会话点对点双栈建联与背景打洞热汇聚。
- `boot_mux_client` / `mux_daemon_spray`：共享守护端口上的多会话混淆建联、对称 NAT 协同喷射与 TCP 同时打开（`obfs_tcp_sim_open`）。
- `dial_mux_tcp_any` 并发连接候选地址，返回首条通过握手验证的路径，并取消其余尝试。候选地址为空或全部失败时立即返回 `Error::Timeout`，无需等到超时。
- `roam_obfs_udp`：网络切换后用新 UDP 端口探测并迁移现有多路径会话。

