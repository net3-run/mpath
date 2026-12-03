# 雙棧打洞與多路徑引導

`mpath-boot` 將多路徑應用的建立連線流程抽成獨立引導層：STUN 反射、公網與覆蓋網/內網四通道並發打洞、UDP 競速、TCP 同時開啟以及斷網換埠漫遊，供 [msync](https://atomgit.com/net3/mpath/tree/main/msync) 與 [bbb](https://atomgit.com/net3/mpath/tree/main/bbb) 共用。

底層使用 [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)、[mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip)、[mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) 與 [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs)。

用戶端按 RFC 8305 並發回退：UDP 打洞起跑 200 ms 後同時撥號全部 TCP 候選，先成功者勝出，UDP 被阻擋時不再等滿整個打洞窗口。候選輪廓先掃描本機介面，沒有公網或 ULA IPv6 時跳過 v6 STUN。

## 使用與介面

```rust
//! 示範建構共享埠視圖、雙棧候選輪廓以及明文/混淆載體。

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
    // 彙總共用的四軌 UDP 埠及 TCP 監聽埠
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // 針對對端可見 IP 建構打洞候選輪廓，並擷取 UDP/TCP 位址清單
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // 供後續建立連線選用的零組態明文或混淆載體
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### 傳輸載體

- `PlainCarrier`：直接使用 `HioLink` 的明文 UDP/TCP 傳輸。
- `ObfsCarrier`：為每條 UDP/TCP 子路徑套用 `ObfsLink`，適配共享埠解多工。
- `AeadCarrier`：方向性 AES-256-GCM 載體，兩套金鑰排程僅擴展一次並由 `Rc` 共享給全部打洞通訊端。

### 埠池與候選輪廓

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`：綁定公網與覆蓋網的 v4/v6 並發通道，並完成 STUN 反射。
- `SharedBootPool`：快取守護程序的 STUN 對應、本機網路卡視圖與監聽埠；`fetch_refresh` / `apply_refresh` 支援無鎖背景增量刷新。
- 閘道埠對應：啟動即探測預設閘道，依 RFC 6886 NAT-PMP / RFC 6887 PCP 申請 UDP/TCP 租約，背景依租期續約並於解構時釋放。每次請求帶短逾時，無閘道或 CI 環境不會阻塞引導。

### 建立連線、復用與漫遊

- `boot_client_p2p` / `boot_server_p2p`：單會話點對點雙棧建立連線與背景打洞熱匯聚。
- `boot_mux_client` / `mux_daemon_spray`：共享守護埠上的多會話混淆建立連線、對稱 NAT 協同噴射與 TCP 同時開啟（`obfs_tcp_sim_open`）。
- `roam_obfs_udp`：網路切換後用新 UDP 埠探測並遷移現有多路徑會話。
