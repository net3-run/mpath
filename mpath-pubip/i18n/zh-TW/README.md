# 雙棧公開網址與網路拓撲偵測

`mpath-pubip` 為多路徑 NAT 穿透提供非同步雙棧公開網 IPv4 / IPv6 偵測、多來源 STUN 行為分類、BitTorrent IPv6 Mainline DHT 冷啟動與跨平台斷線重連監聽。

它將實體網埠公開網址、覆蓋網路虛擬位址與區域網路私網位址分開：公開網發現由多個不同 ASN 的提供者依法定人數共識投票，避免單一節點偽造；覆蓋網自動識別 Tailscale / WireGuard / ZeroTier，並排除 `docker`、`clash` 與 `198.18.0.0/15`。

## 使用與介面

```rust
use std::time::Duration;

use aok::{OK, Void};
use hio::Runtime;
use mpath_pubip::{PubIpCfg, PubIpService, clear_default, install_default};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // 啟動後台公開網址與系統網路變化監聽服務
    let svc = PubIpService::start(PubIpCfg::default());
    install_default(svc.clone());
    // 等待首次雙棧 STUN 與 BT DHT 偵測達成法定人數共識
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

運行在 `hio` 事件迴圈中的雙棧偵測與保活服務：

- IPv4 與 IPv6 各自並發偵測，單棧不可用時互不阻塞；
- 基於 EWMA RTT 與指數冷卻的對沖競速器，按提供者分組投票（`ConsensusTally`）；
- 整合 `PlatformNetMonitor`（Linux `AF_NETLINK`、macOS `PF_ROUTE` 及跨平台輪詢後退），網埠或路由變化後經防抖視窗觸發刷新。

### `DhtProber` 與映像冷啟動

經 [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) 優先查詢阿里、騰訊等 DoH 的 BitTorrent 根節點 AAAA 記錄，並傳送帶 `"want": ["n4", "n6"]` 的 BEP 32 / BEP 42 請求。必要時擷取清華 TUNA、中科大映像的 Ubuntu 官方 `.torrent`，透過 IPv6 Tracker 與 BT `PORT` 封包冷啟動本土低延遲 DHT 網路。

### 快照讀取與跨核複製

`current` 提供執行緒局部、零分配的最新快照讀取。

`replica_channel()` 建立 SPSC 通道；`add_replica_tx(tx)` 將發送端掛到服務，並立即推送一份目前快照。`spawn_replica_listener(rx)` 在 worker 核啟動映像監聽器，不依賴互斥鎖或原子變數即可共享公開網端點。

`trigger_refresh()` 請求後台立即發起一次偵測。

## 功能開關

預設不啟用重型相依，`bbb` 與核心 `msync` 因此維持無 TLS 體積：

- `doh`：RFC 8484 DoH 解析，引入 [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) 與 `hio` 的 TLS/請求堆疊；
- `dht`：BitTorrent Mainline DHT 編解碼，配合 `doh` 可線上偵測；
- `mirror`：IPv6 DHT 映像冷啟動，隱含 `doh` 與 `dht`；
- `netmon`：Linux `AF_NETLINK` / macOS `PF_ROUTE` 原生網路事件監聽，未啟用時後退為輪詢；
- `full`：以上全部。

STUN 反射、本機網卡掃描、共識投票與設定類型始終可用。
