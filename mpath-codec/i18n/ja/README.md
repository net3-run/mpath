# 軽量バイナリのエンコード／デコード

`mpath-codec` は、トランスポートプロトコル向けに、自前実装のビッグエンディアン・エンコード／デコードプリミティブを提供します：固定長整数、正準 LEB128 可変長整数、RFC 9000 QUIC の 2 ビットプレフィックス付き可変長整数、およびゼロコピーでスライスを切り出せる `Reader`。

`Encode` / `Decode` トレイトを実装して独自型に対応でき、シリアライズフレームワークに依存せず、中間バッファも確保しません。

## 使い方とインターフェース

```rust
//! Writer/Reader によるラウンドトリップのエンコード／デコードと QUIC 可変長整数を示します。

use mpath_codec::{Decode, Encode, Reader, Writer, varint};

fn main() -> mpath_codec::Result<()> {
  // 正準 LEB128 可変長整数と文字列を書き込む
  let mut buf = [0u8; 32];
  let len = {
    let mut w = Writer::new(&mut buf);
    w.varint(42)?;
    "mpath".encode(&mut w)?;
    w.position()
  };

  // 同じバッファからゼロコピーで読み戻す
  let mut r = Reader::new(&buf[..len]);
  assert_eq!(r.varint()?, 42);
  assert_eq!(<&str>::decode(&mut r)?, "mpath");
  assert!(r.is_empty());

  // RFC 9000 QUIC の 2 ビットプレフィックス付き可変長整数
  let mut qbuf = [0u8; 8];
  let qlen = varint::encode_quic(16_383, &mut qbuf)?;
  assert_eq!(qlen, varint::quic_len(16_383));
  assert_eq!(varint::decode_quic(&qbuf[..qlen])?, (16_383, qlen));
  Ok(())
}
```

### `Encode` と `Decode`

`Encode::encode(&self, w: &mut Writer)` は呼び出し側のバッファに書き込み、`Decode::decode(&mut Reader)` はスライスから読み取ります。

固定長整数、`bool`、`&str` / `String`、`&[u8]` / `Vec<u8>`、`[u8; N]`、`Option<T>`、2 要素タプル向けに実装済みです。バイト列と文字列には LEB128 の長さを前置し、`Option` は `0` / `1` で表し、整数はすべてビッグエンディアンです。

`decode_exact` はスライス全体をデコードし、末尾に余ったバイトを拒否します。`bytes` フィーチャーを有効にすると、追加で `Bytes` に対応します。

### `Writer` と `Reader`

`Writer::new(&mut [u8])` は固定バッファに書き込み、容量を超えると `BufferFull` を返します。`position` / `rewind` はバックパッチや書き直しに使用し、`fill_u32_be` で予約済みの位置に長さを追記できます。`finish` は書き込み済みのスライスを返します。

`Reader::new(&[u8])` はゼロコピーで読み取ります。`take(n)` は借用スライスを返し、`take_rest` は残りを取得し、`array::<N>()` は固定長配列をコピーし、`skip` は読み取り位置を進めます。`position` / `remaining` / `is_empty` は境界判定に使用します。

### 可変長整数

`varint::encoded_len` は LEB128 のバイト数を計算し、`Writer::varint` と `Reader::varint` は書き込み・読み取りを行います。デコードでは最短形式でないエンコードを拒否します。

`varint::encode_quic` / `decode_quic` は RFC 9000 の 2 ビット長プレフィックス形式を処理し、`quic_len` は必要なバイト数（1、2、4、8 のいずれか）を返し、`QUIC_MAX` は最大値です。

### 補助関数

- `encode_vec` / `decode_vec`：要素数に上限のない、長さプレフィックス付きベクタのエンコード／デコード。デコード時の容量は残りバイト数で制約されます。
- `encode_slice` / `decode_vec_bounded`：明示的な上限が必要な場面向け。デコードは `max_len` と残りバイト数の両方で制約されます。
- `encode_to_vec`：新たに確保したバッファへ書き込み、`BufferFull` が発生すると容量を自動的に倍増します。
- `encode_u32_framed`：`[u32_be 長さ | ペイロード]` 形式を一括で書き出します。
- `encode_vec_uninit`：未初期化の確保領域に直接書き込み、ゼロクリアを回避します。
