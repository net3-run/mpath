# 多路徑多載體傳輸架構

`mpath` 是面向高延遲、高封包遺失與弱算力跨平台節點的獨立多路徑傳輸協定堆疊，採用 `hio` 完成式/就緒式統一非同步驅動與零複製緩衝池，將控制面建聯、NAT 穿透打洞、多載體收發與依流壅塞控制解耦為可插拔 crate 族。

## 模組邊界與相依拓撲

```mermaid
flowchart TD
  App["上層應用或虛擬網路"] --> Boot["mpath-boot (雙棧 4 通道打洞、STUN、TCP 同時開啟與複用引導)"]
  Msync["msync (多路徑增量同步引擎與指令列)"] --> Boot
  Bbb["bbb (跨平台多路徑弱網終端、本地預測與無感知重連)"] --> Boot
  Bbb --> BbbTerm["bbb-term (純狀態機 VT 解析、差異同步與本地預測)"]
  Boot --> Hio["mpath-hio (hio 零複製運行時、UDP/TCP 載體與組裝層)"]
  Boot --> Obfs["mpath-obfs (基於 ihash 的流混淆與 O(1) 對話解複用)"]
  Boot --> Punch["mpath-punch (雙棧打洞策略、DualStackProfile 與協調器)"]
  Boot --> PubIp["mpath-pubip (雙棧公用網探測、BT IPv6 DHT 與網路監聽)"]
  Boot --> Ssh["mpath-ssh (原生 hio SSHv2 控制通道)"]
  Msync --> Hio
  Msync --> Ssh
  Bbb --> Ssh
  PubIp --> Doh["mpath-doh (多源 DoH 解析與防投毒過濾)"]
  PubIp --> Nat["mpath-nat (NatType / STUN / NAT-PMP / PCP)"]
  Hio --> Core["mpath-core (sans-I/O 多路徑狀態機)"]
  Hio --> Ctl["mpath-ctl (控制引導與統一信令)"]
  Hio --> Punch
  Hio --> Link["mpath-link (鏈路位址與 AsyncLink)"]

  Ssh --> Ctl
  Ssh --> Codec["mpath-codec"]
  Punch --> Ctl
  Punch --> Nat
  Punch --> Link

  Nat --> Link
  Core --> Link
  Core --> Cc["mpath-cc (Congestion 與多策略靜態列舉)"]

  Sim["mpath-sim (publish=false 離散網路仿真與複用中繼)"] --> Core
  Sim --> Punch
  Sim --> Nat
  Sim --> Link
  Sim --> Ctl
```

## 控制層協調與打洞流程

`mpath-ctl` 僅相依 `mpath-codec` 與 `thiserror`，不耦合 NAT 分類、打洞策略或數據面。各類信令透過統一訊息信封 `ControlMsg { kind: u16, req_id: u32, payload: Vec<u8> }` 隔離路由空間：

- `0x0000..=0x00FF`：對話初始化與多路徑中繼資料協商
- `0x0100..=0x01FF`：打洞能力畫像交換與雙端防碰撞協調
- `0x0200..=0x02FF`：Cone UDP 多埠協同打洞信令
- `0x0300..=0x03FF`：對稱 NAT 埠預測與掃頻打洞信令
- `0x0400..=0x04FF`：TCP 同時開啟協調信令
- `0x8000..=0xFFFF`：上層業務自訂控制擴展

```mermaid
sequenceDiagram
  participant A as 節點 A (mpath-hio / 仿真)
  participant Ctl as ControlBootstrap / ControlChannel (mpath-ctl)
  participant B as 節點 B

  A->>Ctl: 建聯控制通道 (SSH stdio / 中繼 / 直連)
  Ctl-->>B: 建立雙向可靠控制通道
  Note over A,B: 保底路徑就緒，可透過 RelayLink 零等待建立對話

  par 階段一：畫像交換與角色裁決 (0x0100)
    A->>B: PunchProfile (NatType, 候選位址, local_nonce)
    B->>A: PunchProfile (NatType, 候選位址, remote_nonce)
  end
  Note over A,B: 雙方同時發起打洞時依 local_nonce > remote_nonce 無狀態打破防碰撞僵局

  alt 直連條件滿足
    Note over A,B: 依 9x9 NAT 矩陣選擇策略 (0x0200 Cone / 0x0300 Sym / 0x0400 Tcp)
    A->>B: PunchStrategy::initiate 協同定時信令
    B-->>A: PunchStrategy::respond 回應並綁定本機通訊端
    A<-->B: 同句柄並行探測與 PunchPacket 驗證
    Note over A,B: 零 fd 切換移交 Vec<PunchedPath> 至 mpath-core 多路徑聚合
  else 對稱牆阻斷或路徑逾時退避
    Note over A,B: 進入退避與黑名單保護，保留 RelayLink 兜底通路
  end
```

## 非同步與零複製設計

- 完成式所有權傳遞：`AsyncLink<B: OwnedBuf>` 透過 `send_to(dst, buf)` 與 `recv_from(buf)` 原路歸還緩衝所有權，搭配 `SlabPage` 與 `LocalSlabPool` 實現穩態零堆配置，在 Linux 自動啟用 `UDP_SEGMENT` 批發，在 Windows 與 macOS 無縫運行。
- 控制面與數據面解耦：`ControlBootstrap` 與 `ControlChannel` 僅負責初始信令建聯與無耦合訊息分發，適配 SSH stdio、中繼、自訂傳輸或直連引導。
- 對稱可插拔打洞：`PunchStrategy<B, H>` 統一封裝主動端 `initiate` 與被動端 `respond`，Cone、Sym（含 EasyTier 84/25 通訊端陣列與全週期 LCG 埠噴射）與 TCP 同時開啟策略均合入 `mpath-punch`；`DualStackProfile` 同時並行競爭公用網 IPv4、公用網 IPv6、覆蓋網/內網 IPv4（Tailscale / LAN）與覆蓋網 IPv6 四條獨立通道，首條命中即建立對話，其餘通道透過 `HioMpPathAdder` 線上熱聚合；路徑 MTU 採用 IPv4 `1340->1472 B` 與 IPv6/覆蓋網 `1200->1452 B` 族區別探測，結合 `dont_frag_ok` 防護、`EMSGSIZE` 零 RTT 收窄上界與混合流黑洞偵測按需降檔重探。
- 非同步無阻塞多路徑與依流壅塞調度：每條阻塞路徑由獨立 TX 任務非同步排空，消除慢路徑佇列首端阻塞；`StreamClass` 為高吞吐與點播流指派 `Highspeed`（延遲梯度與隨機封包遺失解耦、trTCM 限速自適應解鎖重探），為背景同步流指派 `Smooth`，並搭配 ECF/BLEST 異質 RTT 調度避免公用網與低延遲隧道混跑觸發重排阻塞；宣告 `RELIABLE_STREAM` 的 TCP 子路徑跳過封包層級重傳與二次壅塞控制。

## 網路仿真選型與內建框架

Rust 常見網路仿真方案比較如下：

| 方案                     | 運行機制                                          | 適用層級                      | 與 `hio` 及傳輸狀態機契合度                                                      |
| :----------------------- | :------------------------------------------------ | :---------------------------- | :--------------------------------------------------------------------------- |
| `bach`                   | 確定性虛擬時鐘與可組合佇列                        | UDP / QUIC 協定堆疊           | 思路最接近，但不原生適配 `AsyncLink<OwnedBuf>` 與多路徑 NAT 矩陣                 |
| `turmoil`                | 攔截 `tokio::net` 注入延遲與封包遺失              | Tokio 分散式服務              | 綁定 `tokio`，不適用於 sans-I/O 與 `hio`                                         |
| `madsim`                 | 替換 Tokio 運行時並劫持時鐘與隨機源               | Tokio 叢集確定性測試          | 強綁定 `tokio`，引入重度運行時耦合                                               |
| `Linkem`                 | Linux `netns` 與核心 `netem` 虛擬網卡             | Linux 真實二進位黑盒壓力測試  | 相依 Linux root 權限，無法在 macOS 本機毫秒級重現                                |
| [mpath-sim](./mpath-sim) | 確定性離散事件時鐘、`LinkProfile` 與 9 態虛擬 NAT | 協定核心、打洞機與 `hio` 驅動 | 零外部運行時相依，支援 10s 內毫秒級重現廣域網封包遺失、ISP 令牌桶限速與 NAT 打洞 |

仿真包在 `Cargo.toml` 中設定 `publish = false`，問題優先於 [mpath-sim](./mpath-sim) 中離線重現與修復，再進行多機公用網實測。

## 模組清單

工作區包含 17 個高內聚包，全量啟用零 `Arc` / `Mutex` / 原子變數與全 `ihash` 靜態閘門：

### 基礎介面與協定層

- [mpath-codec](./mpath-codec)：二進位編碼解碼器，定義 `Reader`、`Writer`、`Encode` 與 `Decode`。
- [mpath-link](./mpath-link)：無運行時耦合的鏈路位址與能力位模型，定義零複製非同步 `AsyncLink<B: OwnedBuf>`。
- [mpath-ctl](./mpath-ctl)：解耦的控制面建聯與信令通道抽象，定義 `ControlBootstrap`、`ControlChannel`、`PeerEndpoint` 與分域 `ControlMsg`。
- [mpath-doh](./mpath-doh)：基於 `hio` 的多源 RFC 8484 DoH 解析器，內建國內外引導 IP 白名單、對沖競速與投毒過濾。
- [mpath-nat](./mpath-nat)：9 態 `NatType` 模型、RFC 5389 STUN 編碼解碼、`NatClassifier` 與 NAT-PMP（RFC 6886）/ PCP（RFC 6887）無狀態編碼解碼。
- [mpath-pubip](./mpath-pubip)：雙棧公用網 IPv4 / IPv6 探測、覆蓋網（Tailscale/WireGuard）位址分軌提取、BT IPv6 Mainline DHT（BEP 32 / BEP 42）與大學鏡像冷啟動、跨平台斷線事件監聽及跨核心 SPSC 快取。
- [mpath-obfs](./mpath-obfs)：支援極速 `ihash` 混淆頭（20 位元組）與單遍硬體 `AES-128/256-GCM` / `AEGIS-128L` AEAD（32 位元組），結合 `O(1)` 對話解複用與 `2048` 位滑動視窗防重放。

### 壅塞控制、核心、打洞與運行時層

- [mpath-cc](./mpath-cc)：多策略靜態列舉壅塞控制引擎（`Congestion` 提升共享 `CoreState`，涵蓋 `Highspeed`、`Smooth`、`Balanced`、`Fixed` 策略及熱切換）。
- [mpath-core](./mpath-core)：純 sans-I/O 多路徑 ARQ 狀態機，提供獨立封包編號空間、`FlightRing` 定長環形在途追蹤、滑動位圖 `RecvBitmap`、跨路徑 64-bit `SNACK`、`ACK_FREQUENCY` 降頻、`SkipSeq` 退休、`RELIABLE_STREAM` 旁路、微冗餘尾封包複製與 `on_datagram_bytes` 零複製接收路徑。
- [mpath-punch](./mpath-punch)：雙棧並行打洞協調與多策略實現，內建 `DualStackProfile`、`PunchCoordinator` 以及 Cone UDP（`0x0200`）、對稱 NAT 預測掃頻（`0x0300`）、TCP 同時開啟（`0x0400`）策略。
- [mpath-hio](./mpath-hio)：基於 `hio` 的單核心零複製非同步運行時與傳輸載體，提供 `SlabPage`、`LocalSlabPool`、批次收發與 `UDP_SEGMENT` / `ECN_ECT0` 卸載、4 級位圖 `MuxTimerWheel`、`HioUdpLink`、`TcpLink` / `TcpListener`、`HioPunchHost`、`HioMpMux`、`HioMpPathAdder` 動態熱加路徑及死路徑槽位回收與 `MpShardHandle`。
- [mpath-boot](./mpath-boot)：可複用的雙棧 4 通道打洞、UDP 競速、TCP 同時開啟、熱匯聚與漫遊引導層，供 `msync` 與 `bbb` 等上層工具直接接入。
- [mpath-ssh](./mpath-ssh)：基於 `hio` 原生實現的非同步 SSHv2 控制面通道，無需派生外部 `ssh` 程序即可經標準流傳輸 `ControlMsg`。

### 應用終端、同步引擎與仿真包

- [bbb-term](./bbb-term)：無運行時相依的終端狀態機（VT 解析器、Screen 網格差異計算、ANSI 增量渲染與本地推測回顯引擎）。
- [bbb](./bbb)：跨平台多路徑弱網互動終端與單行指令執行工具，結合 `mpath-boot` 全通道打洞、`bbb-term` 預測回顯與無縫自動重連。
- [msync](./msync)：基於 FastCDC 分塊、範圍摘要比對、零 RTT 增量直推、`Rc<[ChunkMeta]>` 與每核心 SPSC `ComputePool`、自適應 `zstd` 透傳、SSH 控制引導、作業系統隨機固定多埠池與解耦 UDP/TCP 並行的多路徑高速增量同步引擎。
- [mpath-sim](./mpath-sim)：確定性離散事件網路仿真、ISP 令牌桶限速、`ChannelData` 複用中繼 `RelayLink`、9 態虛擬 NAT 與端對端故障注入及 NAT 打洞測試包（`publish = false`）。
