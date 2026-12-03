# 多路徑可靠傳輸協定

`MpSession` 是無 I/O 的多路徑可靠傳輸狀態機：呼叫端將收到的資料報與 `Instant` 送入，取出待發資料報。握手、每路徑獨立封包編號空間、跨路徑選擇性重傳、流調度與壅塞控制皆在狀態機內完成。

同一工作階段可依流選擇 `Control` / `Highspeed` / `Smooth` 發送通道，每條路徑維護高速與平滑兩條壅塞控制通道；路徑可追加、退役、原址接管與重新綁定，用於多網卡、漫遊與故障切換。

核心不依賴非同步執行階段。線格式重用 [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec)，壅塞演算法重用 [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc)，非同步驅動見 [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) 與 [hio](https://atomgit.com/net3/hio)。

## 效能

${ ./bench/overview.md }

## 使用與介面

```rust
//! 示範在記憶體回環佇列上建立兩個無執行階段 `MpSession` 對端，並交換資料。

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // 取出本輪待發資料報，逐封包交給對端
  let mut q = VecDeque::new();
  src.poll_transmit(now, &mut |_, buf| {
    q.push_back(buf.to_vec());
    buf.len()
  });
  while let Some(pkt) = q.pop_front() {
    if dst.path_cnt() == 0 && (dst.role() == Role::Server || dst.is_known_peer(src_addr)) {
      let _ = dst.add_path_with_caps(0, src_addr, LinkCaps::NONE, now);
    }
    let _ = dst.on_datagram(0, &pkt, now);
  }
}

fn main() -> aok::Result<()> {
  let mut now = Instant::now();
  let cli_addr = LinkAddr::loopback_v4(40001);
  let srv_addr = LinkAddr::loopback_v4(40002);

  // 伺服器端預設本機端口，客戶端主動新增伺服器端路徑
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // 往返握手，直到雙方進入 Active
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // 開啟高速有序流，寫入並結束
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // 驅動對端重新組裝，取出完整分塊
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if let Some(chunk) = server.poll_chunk() {
      assert_eq!(chunk.data.as_ref(), b"hello mp");
      break;
    }
    now += Duration::from_millis(2);
  }

  client.close(CloseReason::Normal, now);
  pump(&mut client, &mut server, cli_addr, now);
  Ok(())
}
```

### `MpSession`

`new(role, cfg, local_port_li, now)` 建立工作階段；`state`、`role`、`conv`、`is_active`、`is_closed`、`peer_caps`、`peer_mtu` 查詢連線狀態。

資料入口為 `on_datagram(path_id, &[u8], now)` 與零複製的 `on_datagram_bytes(path_id, Bytes, now)`，回傳值為消耗的位元組數。資料出口為 `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)`，或使用 `TxSink` 的 `poll_transmit_into` 原址寫入呼叫端緩衝池。`next_timer(now)` 回傳下一個需要驅動的時刻。

流介面：`open_stream(class, ordered)` 建立流，`queue_send` / `queue_send_or_return` 寫入，`finish_stream` 結束發送，`poll_chunk` 取出 `Chunk { stream, data, fin }`，`set_stream_class` 可對活動流原址切換通道。

工作階段級不可靠資料報由 `max_datagram_payload`、`queue_datagram` 與 `poll_datagram` 處理。

### 路徑管理

`add_path` / `add_path_with_caps` / `add_path_with_meta` 追加路徑並回傳路徑編號。`add_path_with_meta` 依位址族選擇初始 MTU 與探測上限：IPv4 從 1340 位元組起、上限 1472，IPv6 從 1200 位元組起、上限 1452，巨幀提示可達 8972。附帶 `MAY_FRAGMENT` 時跳過向上探測；支援不分片時由 `on_path_emsgsize` 零 RTT 縮窄上界，再依台地與早停步長上探。小包正常而大包連續遺失時判定為黑洞，降回 1200 後依 3、8、15、30 秒退避重新探測。

- `add_path_at` 以新鏈路原址接管退役槽位，保留線路封包編號狀態。
- `retire_path` / `retire_stale_path` 退役指定或長期無回應之路徑，`free_path_slot_cnt` 查詢可回收槽位。
- `rebind_path` 在位址變化後重新綁定對端，`find_rebind_path` 查詢可重新綁定之路徑。
- `on_path_lost` 標記路徑遺失，`drain_path` 在排空在途封包後關閉。
- `register_peer_addr` / `is_known_peer` 維護可接受的對端位址，`observed_addr` / `announce_observed_addr` 處理 NAT 觀測位址。

### 流、壅塞與資料報

`StreamClass` 分 `Control`（訊令與目錄）、`Highspeed`（前台批次）與 `Smooth`（背景與低延遲）；調度順序為 `Control > Highspeed > Smooth`，`Smooth` 保留防飢餓下限。`set_congestion_mode(mode, now)` 對全部非可靠路徑切換 `mpath-cc` 模式。

`PathState` 為 `Probe`、`Active`、`Standby`、`Draining`、`Closed`，`is_live` 判斷是否仍可承載流量。`CloseReason` 區分正常關閉、逾時、忙碌、協定錯誤、拒絕、版本不匹配與工作階段不匹配等。

### 觀測

`stats()` 回傳 `SessionStats`，包含狀態、工作階段編號、路徑數、活動路徑數、視窗與在途位元組、交付速率與 pacing 速率、最小 `srtt`、最大佇列延遲、最差封包遺失率、重傳封包數、接收緩衝區與發送佇列。

`path_stat_into(&mut Vec<PathStat>)` 填充逐路徑快照，欄位含 `link_idx`、`slot`、`state`、`reliable`、`ipv6`、`remote`、`srtt_us`、`loss_ppm`、`cwnd`、`inflight`、`delivered`、`rx_byte`、`mtu`。`path_bind`、`path_mtu`、`path_srtt`、`path_delivered`、`path_rx_byte` 提供單項查詢。

### 線格式與 FEC

`wire` 模組匯出 11 位元組封包頭、可組合幀、`AckFrame` / `SackRange`、`Hello` / `HelloAck`、`CloseReason` 與 `PacketKind` 等型別，可脫離工作階段建構或檢查資料封包。

`fec` 模組匯出 `FecEncoder`、`FecDecoder` 與 `FecParityFrame`，在工作階段之外提供分組前向錯誤更正；`MpConfig` 的 `fec_group_len` 與 `fec_parity_cnt` 控制工作階段內的預設比例。

### 設定

| 欄位                               | 預設值         | 意義                 |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472    | 初始與上限 MTU       |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB | 工作階段視窗         |
| `path_max`                         | 32             | 路徑上限             |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16      | 延遲與降頻確認       |
| `keepalive` / `idle_timeout`       | 15 s / 60 s    | 保活與閒置逾時       |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0          | FEC 分組與校驗封包數 |
| `cc`                               | 預設           | 路徑壅塞控制設定     |

## 效能評測明細

${ ./bench/detail.md }
