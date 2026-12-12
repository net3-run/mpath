# NAT 行為分類與 STUN 編解碼

`mpath-nat` 是無 I/O 的 NAT 判定庫：將 STUN 偵測取得的映射地址歸納成 9 種 NAT 行為，並根據端口偏移判斷對稱 NAT 是否可預測、能否直接打洞。

同一個 crate 也提供 RFC 5389 STUN 綁定封包的編解碼、NAT-PMP 與 PCP 端口映射封包的解析，以及供並發偵測複用的 EWMA 與對沖延遲計算。

## 使用與介面

```rust
//! 展示 STUN 綁定封包的編解碼與 NAT 行為分類。

use std::{error::Error, net::SocketAddr};

use mpath_nat::{NatClassifier, NatProbeInput, NatType, StunReq, StunResp};

fn main() -> Result<(), Box<dyn Error>> {
  let tx_id = [7u8; 12];
  let req = StunReq {
    tx_id,
    change_ip: true,
    change_port: false,
    add_fingerprint: true,
  };

  // 編碼請求並回讀，驗證 FINGERPRINT 與欄位是否一致
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // 建構攜帶映射地址的回應並解碼
  let mapped: SocketAddr = "203.0.113.10:41000".parse()?;
  let resp = StunResp {
    tx_id,
    mapped: Some(mapped),
    other: None,
    add_fingerprint: true,
  };
  let rlen = resp.encode_to(&mut raw)?;
  let got = StunResp::decode_from(&raw[..rlen])?;
  assert_eq!(got.mapped, Some(mapped));

  // 依觀測結果判定 NAT 行為：映射不變且未收到換 IP/端口的回應
  let report = NatClassifier::classify(&NatProbeInput {
    local_addr: Some("192.168.1.2:5000".parse()?),
    mapped_primary: Some(mapped),
    mapped_other: Some(mapped),
    ..Default::default()
  });
  println!("{:?} stride={}", report.nat, report.stride);
  assert_eq!(report.nat, NatType::PortRestricted);
  Ok(())
}
```

完整程式碼請見 [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs)。

### `NatType`

包含 9 個取值的枚舉，對應 RFC 5780 與具可預測步長的對稱 NAT：

- `OpenInternet`：本機公用地址與映射地址一致。
- `NoPat`：公用 IP，但端口被 1:1 改寫。
- `FullCone`、`Restricted`、`PortRestricted`：端點無關映射的錐形 NAT，差異在於入站過濾條件。
- `Symmetric`：映射端口隨目的地址變化，偏移無法預測。
- `SymUdpFirewall`：只放行已有出站記錄的目的，映射本身不隨目的變化。
- `SymmetricEasyInc`、`SymmetricEasyDec`：端口以固定正/負步長遞增，可預測且可用於端口噴灑。

判定輔助：`is_open`、`is_cone`、`is_easy_sym`、`is_symmetric`。序列化使用 `as_u8` / `from_u8`，並實作 `Encode` / `Decode`。

### `NatClassifier`

`NatProbeInput` 接收一次偵測的全部原始觀測：

- `local_addr`：本機綁定地址。
- `mapped_primary`：主 STUN 端點回報的外部地址。
- `mapped_other`：同一個本機 socket 請求第二個 STUN 端點時取得的映射。
- `mapped_stun_li`：依查詢順序記錄的多個獨立 STUN 映射。
- `recv_change_ip_port`、`recv_change_port`：RFC 5780 換 IP/換端口的回應封包是否到達。
- `port_sample_li`：多次順序綁定取得的映射端口，用於推斷步長。

`NatClassifier::classify(&input)` 回傳 `NatReport { nat, mapped, stride }`。`stride` 為推斷出的端口步長，無法推斷時為 0。

### STUN 封包

`StunReq` 表示 Binding Request，欄位為 12 位元組的 `tx_id`、`change_ip`、`change_port` 與 `add_fingerprint`。`encode_to(&mut buf)` 寫入封包並傳回長度，`decode_from(pkt)` 驗證 magic cookie 與 FINGERPRINT。`StunResp` 攜帶 `mapped` 與 `other` 兩個可選端點，編解碼介面相同。

### 埠位映射

- `MapRequest` + `MapProtocol`：`encode_natpmp` 產生 NAT-PMP 請求，`encode_pcp` 產生 PCP 請求。
- `decode_natpmp_map` / `decode_pcp_map`：解析回應，取得 `MapLease` 或 `PcpMapResponse`。
- `renew_after_sec`：依租約期限給出續約時間。

### 延遲估算

`EwmaRtt` 以 `record_ok(rtt_us)` 彙整成功樣本（alpha 為 1/4），`record_fail(now_ns)` 指數退避進入冷靜期，`in_cooldown` 查詢是否仍在冷靜期。

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` 取 RTT 的 p75 乘以 1.5，限制在給定區間內，作為並發請求的對沖延遲；無樣本時傳回 `fallback`。

### 相關 crate

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec)：二進位讀寫與 `Encode` / `Decode`。
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：依分類結果選擇打洞策略。
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim)：模擬 9 狀態 NAT 閘道。
