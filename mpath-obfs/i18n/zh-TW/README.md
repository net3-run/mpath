# 基於 `ihash` 的封包混淆與解複用

`mpath-obfs` 為多路徑傳輸提供輕量級流混淆、標籤完整性校驗以及共享埠 `O(1)` 會話路由，搭配 [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) 可直接包裝任意零複製非同步鏈路。

協議提供兩種固定封包標頭：`ihash` 流混淆模式為 20 位元組（`wire_sid(8) | nonce(8) | tag(4)`），AEAD 模式（`Aes128Gcm` / `Aes256Gcm` / `Aegis128L`）為 32 位元組（額外攜帶 16 位元組認證標籤），均支援共享固定埠下的 `O(1)` 會話解複用。

## 效能比較

${ ./bench/overview.md }

## 使用與介面

```rust
//! 示範 `ObfsKey` 原地封包、`O(1)` 會話識別與原地解包。

use mpath_obfs::{OBFS_HDR_LEN, ObfsKey};

fn main() -> aok::Result<()> {
  let key = ObfsKey::from_uuid([0x42; 16]);
  let payload = b"hello mpath-obfs";

  let mut pkt = vec![0u8; OBFS_HDR_LEN + payload.len()];
  pkt[OBFS_HDR_LEN..].copy_from_slice(payload);

  // 原地混淆明文並在前 20 位元組寫入混淆標頭與校驗標籤
  let total = key.seal_in_place(true, 1, &mut pkt, payload.len())?;
  assert_eq!(total, pkt.len());

  // 共享埠多工器無需持有完整會話狀態即可 O(1) 擷取會話識別碼
  let peeked_sid = ObfsKey::peek_session_id(&pkt);
  assert_eq!(peeked_sid, Some(key.session_id()));

  // 校驗標籤並原地還原明文切片
  let plain = key.open_in_place(&mut pkt)?;
  assert_eq!(plain, payload);
  Ok(())
}
```

完整程式碼見 [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs/examples/basic.rs)。

### `ObfsKey` 與訊框格式

- `ObfsKey::from_uuid(uuid)`：從 16 位元組會話 UUID 衍生會話路由 ID、標籤種子與隨機數鹽。
- `ObfsKey::peek_session_id(pkt)`：不解密有效負載即可從 20 位元組封包標頭還原 `session_id()`。
- `seal_in_place` / `seal_into`：`ihash` 模式下產生方向區分 nonce、互斥或金鑰流與 32 位標籤；`ObfsMode` 開啟 AEAD 時另提供 `seal_aead_in_place`、`seal_aead256_in_place` 與 `seal_aegis_in_place`。
- `open_in_place` / `open_shift`：校驗會話 ID 與 32 位標籤並原地解除混淆。
- `open_in_place_table`：在上述校驗上增加方向位與多發送者重放表，適合伺服端為同一會話的漫遊路徑重用同一張表。

### `ObfsLink` 鏈路包裝器

實作 [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) 的 `AsyncLink<B>` 特徵：

- 收發過程在呼叫方歸還的 `OwnedBuf` 內完成原地處理與校驗，不額外配置堆積緩衝區。
- `recv_meta_bytes` 直接在 `BytesMut` 上原地解包，GRO 分段共享同一塊接收記憶體；`try_recv_mmsg` 原地驗證後透過 `RxMeta::head` 與 `buf_idx` 零搬移交付。
- 透過 `new_aead`、`new_aead256`、`new_aead256_shared` 與 `new_aegis` 可啟用 AES-128-GCM、共享輪換金鑰的方向性 AES-256-GCM 或 AEGIS-128L，並對應提供 `open_aead_in_place`、`open_aead256_in_place` 與 `open_aegis_in_place`。
- 所有建構函式預設啟用方向校驗與 2048 位元組滑動重放視窗；重放表從 8 個 sender 起按需增長，涵蓋伺服端的多路徑與打洞探測扇出。僅在上層已做同等校驗時才用 `without_replay_guard` 關閉。
- 所有建構函式都會透過 `getrandom` 為每條鏈路分配獨立的 23 位發送者 ID，使同一會話的兄弟路徑不重用 nonce；`with_tx_ctr` 僅覆寫低 40 位封包序號，耗盡時回傳 `mpath_link::Error::NonceExhausted`。
- 透傳底層鏈路的 `send_many` 與 Linux GSO 批次傳送能力。

## 效能評測明細

${ ./bench/detail.md }
