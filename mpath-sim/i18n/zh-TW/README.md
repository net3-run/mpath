# 確定性網路與 NAT 模擬器

`mpath-sim` 讓多路徑協定在純記憶體中執行：虛擬時鐘推進離散事件，9 狀態 NAT 閘道決定映射與過濾，鏈路按設定施加延遲、封包遺失與限速，同一份程式碼可在毫秒內跑完分鐘級的 WAN 情境，且結果可重現。

它不綁定真實網卡，也不依賴非同步執行時，透過 `SimWorld` 公開節點、socket、鏈路與打洞主機，供單元測試與回歸用例直接驅動。

## 使用與介面

```rust
//! 範例展示如何在確定性虛擬網路中完成握手並傳輸一條流。

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // 固定種子讓封包遺失、抖動與時序完全可重現
  let world = SimWorld::new(0x2026_1201);
  let profile = LinkProfile {
    prop_delay: Duration::from_millis(40),
    ..Default::default()
  };
  let cli_node = world.add_node(NatType::FullCone, Ipv4Addr::new(198, 51, 100, 1), profile);
  let srv_node = world.add_node(
    NatType::OpenInternet,
    Ipv4Addr::new(198, 51, 100, 2),
    profile,
  );

  // 綁定虛擬 socket，並取得伺服器的公開位址
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // 每次推進 2 ms 虛擬時間，直到雙方完成握手
  let step = Duration::from_millis(2);
  while !cli.is_active() || !srv.is_active() {
    drive_session_pair(
      &world,
      &mut cli,
      &mut srv,
      from_ref(&cli_link),
      from_ref(&srv_link),
      step,
    );
    if world.elapsed() > Duration::from_secs(10) {
      return Err(io::Error::other("handshake timeout").into());
    }
  }

  // 傳送一條流並由對端讀取，最後以 FIN 結束
  let stream = cli.open_stream(StreamClass::Highspeed, true);
  cli.queue_send(stream, Bytes::from_static(b"hello mpath-sim"))?;
  cli.finish_stream(stream)?;

  let mut got = Vec::new();
  while got.is_empty() {
    drive_session_pair(
      &world,
      &mut cli,
      &mut srv,
      from_ref(&cli_link),
      from_ref(&srv_link),
      step,
    );
    while let Some(chunk) = srv.poll_chunk() {
      got.extend_from_slice(&chunk.data);
    }
    if world.elapsed() > Duration::from_secs(10) {
      return Err(io::Error::other("transfer timeout").into());
    }
  }
  println!("虛擬時間 {:?} 收到 {} 位元組", world.elapsed(), got.len());
  Ok(())
}
```

完整程式碼請見 [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs)。

### `SimWorld`

`SimWorld::new(seed)` 建立可複製的世界句柄，相同的種子與操作序列會產生相同的結果。

- `add_node` / `add_node_with_nat`：加入節點與 NAT 行為，回傳節點 ID。
- `bind_socket` / `bind_socket_with_mtu`：在節點上綁定虛擬 UDP 或 TCP socket。
- `node_pub_addr`：取得節點經過 NAT 映射後的公開位址。
- `set_node_profile` / `set_socket_profile`：替換鏈路參數。
- `set_blackout` / `set_socket_blackout`：模擬鏈路中斷。
- `rebind_nat`：讓節點更換公開 IP，以覆蓋漫遊情境。
- `node_stat`：讀取累計收發量、封包遺失與 ECN 計數。
- `now` / `elapsed` / `advance_by` / `step`：推進虛擬時間。
- `enable_pcap` / `take_pcap`、`enable_trace` / `take_trace`：封包擷取與逐封包標頭軌跡。

### `LinkProfile`

描述一條單向鏈路的實體與營運商特徵，預設值即為一條 20 ms 的乾淨鏈路：

- `prop_delay`、`jitter`：傳播延遲與均勻抖動。
- `bw_bps`、`queue_byte_cap`：DropTail 瓶頸頻寬與佇列上限。
- `policer_bps`、`policer_burst_byte`、`policer_peak_bps`、`policer_peak_burst_byte`、`policer_ecn`：單速率或雙速率令牌桶，可遺失封包或標記 ECN。
- `loss_ppm`、`ge_enter_ppm`、`ge_stay_ppm`：獨立封包遺失與 Gilbert-Elliott 突發封包遺失。
- `reorder_ppm`、`reorder_delay`、`heavy_tail_ppm`、`heavy_tail_delay`：亂序與重尾延遲尖峰。
- `ack_compress_span`：合併小型 ACK。
- `blackout`、`block_udp`、`mtu`：中斷鏈路、僅阻擋 UDP、路徑 MTU 黑洞。
- `codel_target`、`codel_interval`、`codel_ecn`：CoDel 主動佇列管理。
- `tcp_rto`：可靠 TCP 載體遺失分片後的重新傳輸等待時間。

`SimLinkStat` 彙總每個方向的收發位元組與封包數量，以及隨機、佇列、令牌桶、NAT、MTU、CoDel、黑洞等封包遺失原因、ECN 標記與 TCP 重新傳輸計數。

### `SimNat`

`SimNat` 是按 `NatType` 路由的真實狀態閘道：為錐形 NAT 維護端點無關的映射，為對稱 NAT 按目的元組指派埠位，並分別實作端點無關、位址相關與埠位相關的入站過濾。`with_port_range` 可收窄或放寬映射埠位空間，用於製造硬對稱情境。

### 驅動會話

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`：推進一對會話的收發與計時器。
- `drive_flow_li(world, flow_li, step)`：同時推進多組 `SimFlow`，並共用同一個瓶頸節點。
- `run_pair(world, future_a, future_b, max_sim_dur)`：在虛擬時間上並行輪詢兩個 future，適用於打洞等非同步流程。

### 打洞與中繼

`world.host(node_id)` 回傳 `SimPunchHost`，實作 `mpath_punch::PunchHost`，讓真實的打洞策略可在模擬節點上執行。`SimControlPair::new(world, ep_a, ep_b, one_way)` 產生一對帶有傳播延遲的控制通道，同時實作 `ControlChannel` 與 `PunchSignal`。

`RelayLink::new(inner, relay_addr, peer_addr, channel)` 在任意鏈路上新增 4 位元組的 `ChannelData` 標頭，並按通道複用中繼流量；`RelayQueue::push_drop_oldest` 與 `PushOutcome` 提供有界佇列與遺失策略，`ChannelDataHdr` 負責標頭的編碼與解碼。

### 封包擷取與軌跡

`PcapWriter` 可寫出 libpcap 格式，方便使用 Wireshark 檢查；`SimPacketTrace` 記錄每個已傳送報文的節點、封包類型、序號與長度，用於斷言開銷與 FEC 比例。

### 相關 crate

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：被測的 sans-I/O 會話。
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：鏈路與緩衝抽象。
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat)：NAT 類型定義。
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：在模擬宿主上執行打洞策略。
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：同一會話在真實執行時上的實現。
