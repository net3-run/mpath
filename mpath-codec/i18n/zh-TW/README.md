# 輕量二進位編解碼

`mpath-codec` 為傳輸協議提供手寫的大端序編解碼原語：定長整數、規範 LEB128 變長整數、RFC 9000 QUIC 兩比特前綴變長整數，以及可零拷貝切片的 `Reader`。

透過 `Encode` / `Decode` 特徵接入自訂類型，不依賴序列化框架，也不分配中間緩衝。

## 使用與介面

```rust
//! 示範 Writer/Reader 往返編解碼與 QUIC 變長整數。

use mpath_codec::{Decode, Encode, Reader, Writer, varint};

fn main() -> mpath_codec::Result<()> {
  // 寫入規範 LEB128 變長整數與字串
  let mut buf = [0u8; 32];
  let len = {
    let mut w = Writer::new(&mut buf);
    w.varint(42)?;
    "mpath".encode(&mut w)?;
    w.position()
  };

  // 從同一緩衝區零拷貝讀回
  let mut r = Reader::new(&buf[..len]);
  assert_eq!(r.varint()?, 42);
  assert_eq!(<&str>::decode(&mut r)?, "mpath");
  assert!(r.is_empty());

  // RFC 9000 QUIC 兩比特前綴變長整數
  let mut qbuf = [0u8; 8];
  let qlen = varint::encode_quic(16_383, &mut qbuf)?;
  assert_eq!(qlen, varint::quic_len(16_383));
  assert_eq!(varint::decode_quic(&qbuf[..qlen])?, (16_383, qlen));
  Ok(())
}
```

### `Encode` 與 `Decode`

`Encode::encode(&self, w: &mut Writer)` 寫入呼叫方緩衝；`Decode::decode(&mut Reader)` 從切片讀取。

已為定長整數、`bool`、`&str` / `String`、`&[u8]` / `Vec<u8>`、`[u8; N]`、`Option<T>` 與二元組實作。位元串和字串前置 LEB128 長度；`Option` 以 `0` / `1` 標記；整數一律大端序。

`decode_exact` 解碼整段切片並拒絕隨尾位元。啟用 `bytes` 特性後額外支援 `Bytes`。

### `Writer` 與 `Reader`

`Writer::new(&mut [u8])` 從固定緩衝寫入，越界回傳 `BufferFull`；`position` / `rewind` 用於回填或重寫，`fill_u32_be` 可在預留位置補寫長度。`finish` 回傳已寫入的切片。

`Reader::new(&[u8])` 零拷貝讀取。`take(n)` 回傳借用切片，`take_rest` 取剩餘部分，`array::<N>()` 複製定長陣列，`skip` 前進。`position` / `remaining` / `is_empty` 用於邊界判斷。

### 變長整數

`varint::encoded_len` 計算 LEB128 位元數；`Writer::varint` 與 `Reader::varint` 寫讀，解碼拒絕非最短編碼。

`varint::encode_quic` / `decode_quic` 處理 RFC 9000 的兩比特長度前綴格式，`quic_len` 回傳所需位元數（1、2、4 或 8），`QUIC_MAX` 為最大值。

### 輔助函數

- `encode_vec` / `decode_vec`：無數量上限的帶前綴向量編解碼；解碼容量受剩餘位元約束。
- `encode_slice` / `decode_vec_bounded`：需要顯式上限的場景，解碼同時受 `max_len` 與剩餘位元約束。
- `encode_to_vec`：寫入新分配緩衝，遇到 `BufferFull` 自動倍增。
- `encode_u32_framed`：一次寫成 `[u32_be 長度 | 負載]`。
- `encode_vec_uninit`：直接在未初始化容量上寫入，避免清零。
