# 與運行時無關的 NAT 打洞協調

`mpath-punch` 負責在 NAT 後方打通兩條路徑：交換雙方的 NAT 類型與候選位址，選擇直連、錐形、對稱或中繼策略，並在偵測成功後交出可直接交付給會話的鏈路；UDP 不可用時還可改用 TCP 同時開啟。

crate 本身不碰觸 socket 與時鐘，所有 I/O 都透過 `PunchHost`，所有信令都透過 `PunchSignal` 注入，因此同一套策略既可在真實 `hio` 運行時的 [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) 上執行，也可在確定性模擬器 [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim) 中執行。

## 使用與介面

```rust
//! 範例展示如何根據雙方的 NAT 類型選擇打洞策略，並驗證打洞偵測封包。

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // 錐形 NAT 對可預測的對稱 NAT 使用對稱側埠位預測
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // 偵測封包固定為 32 位元組，內含 magic 與 CRC32 校驗
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // 對端以自身的 nonce 回覆 Pong
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

完整程式碼請見 [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs)。

### 策略選擇

`select_punch_method(local, remote)` 將雙方的 `NatType` 彙整為 `UdpNatClass`（`Open`、`Cone`、`EasySym`、`HardSym`、`Unknown`），再查閱決策表取得 `PunchMethod`：

- `Direct`：雙方皆位於公網，直接連線。
- `Cone`：任一方為開放式，或雙方皆為錐形。
- `SymToCone`：錐形與對稱的組合。
- `BothEasySym`：雙方皆為可預測步長的對稱 NAT。
- `TcpSimOpen`：由呼叫方在 UDP 路徑不可用時另行選取 `TcpPuncher`，決策表不會回傳此值。
- `RelayOnly`：任一方未知或為硬對稱，只能透過中繼。

### `PunchProfile` 與候選位址

`PunchProfile` 攜帶 `nat`、預測步長 `stride`、用於衝突裁決的 `nonce`，以及最多 `MAX_CANDIDATE_CNT` 個 `Candidate`。`Candidate` 由 `LinkAddr`、優先級與是否為反射位址組成，並實作 `Encode` / `Decode`，可直接放入控制訊息的負載中。

### `PunchPacket`

固定 32 位元組的偵測封包，magic 與版本之後依次為 `kind`（`Ping` / `Pong`）、`flag`、`session_token`、`sender_nonce`、`seq`，結尾 4 位元組為 CRC32。

- `ping(session_token, sender_nonce, seq)` 產生偵測封包。
- `pong(local_nonce)` 產生應答。
- `encode_to(buf)` 將資料寫入並回傳長度。
- `decode_verify(pkt)` 校驗長度、magic、版本與 CRC32。

### `PunchCoordinator`

協調一次打洞的完整流程如下：

- `negotiate(signal, local, req_id)` 交換 `PunchProfile`，根據 `nonce` 的大小取得 `GlareRole`，並回傳遠端 profile、選定的方法與角色。
- `run_strategy(peer_key, role, ctx, strategy)` 在退避、黑名單與對稱打洞互斥鎖的保護下執行策略，並回傳 `Vec<PunchedPath>`。

`resolve_glare` 以確定性的方式進行同時發起裁決。`PunchBackoff` 根據失敗次數進行指數退避，`PunchBlacklist` 在連續失敗後暫時封禁對端，`SymPunchLock` 則確保同一時刻只執行一個重型對稱打洞。

### 內建策略

- `ConePuncher`：交換候選位址後雙向傳送偵測封包，適用於錐形 NAT。
- `SymPuncher`：`sym_to_cone()` 用於錐形對稱，`both_easy_sym()` 用於雙方皆為可預測的對稱；內部使用 `PortSpray` 在預測埠位附近進行噴灑。
- `TcpPuncher`：複用相同的本地位埠進行 TCP 同時開啟並驗證連線。

這些策略都實作 `PunchStrategy`，提供 `method`、`signal_range`、`initiate` 與 `respond`，由 `PunchCoordinator` 呼叫。

### `PunchHost` 與 `PunchSignal`

`PunchHost` 抽象化 I/O 與時鐘：分配／回收緩衝區、綁定 UDP、綁定埠位池、TCP 同時開啟、睡眠、取得目前時間、設定反射位址與 TTL。真實實作請見 `mpath-hio` 中的 `HioPunchHost` 與 `ObfsPunchHost`，模擬實作則見 `SimPunchHost`。

`PunchSignal` 只要求能傳送與接收 `ControlMsg`。`CtlPunchSignal` 可將任意 `mpath_ctl::ControlChannel` 適配為信令通道。

### 相關 crate

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat)：NAT 類型與步長。
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl)：控制訊息與信令通道。
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：鏈路與位址抽象。
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：真實 socket 主機。
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim)：確定性主機與 NAT 模擬。
