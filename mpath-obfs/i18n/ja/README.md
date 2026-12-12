# `ihash` に基づくパケットの難読化とデマルチプレックス

`mpath-obfs` は、マルチパス伝送において軽量なフロー難読化、タグの完全性検証、および共有ポートでの `O(1)` セッションルーティングを提供します。[mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) と組み合わせることで、任意のゼロコピー非同期リンクを直接ラップできます。

プロトコルは2種類の固定ヘッダーを提供します。`ihash` フロー難読化モードは20バイト（`wire_sid(8) | nonce(8) | tag(4)`）、AEADモード（`Aes128Gcm` / `Aes256Gcm` / `Aegis128L`）は32バイト（さらに16バイトの認証タグを付帯）で、いずれも共有固定ポート下での `O(1)` セッションデマルチプレックスに対応します。

## パフォーマンス比較

${ ./bench/overview.md }

## 使用方法とインターフェース

```rust
//! `ObfsKey` によるインプレースパケットエンカプセル、`O(1)` セッション識別、およびインプレースデカプセルのデモ。

use mpath_obfs::{OBFS_HDR_LEN, ObfsKey};

fn main() -> aok::Result<()> {
  let key = ObfsKey::from_uuid([0x42; 16]);
  let payload = b"hello mpath-obfs";

  let mut pkt = vec![0u8; OBFS_HDR_LEN + payload.len()];
  pkt[OBFS_HDR_LEN..].copy_from_slice(payload);

  // 平文をインプレースで難読化し、先頭20バイトに難読化ヘッダーと検証タグを記述
  let total = key.seal_in_place(true, 1, &mut pkt, payload.len())?;
  assert_eq!(total, pkt.len());

  // 共有ポートリマルチプレクサは、完全なセッション状態を保持することなく O(1) でセッション識別子を抽出可能
  let peeked_sid = ObfsKey::peek_session_id(&pkt);
  assert_eq!(peeked_sid, Some(key.session_id()));

  // タグを検証し、インプレースで平文スライスを復元
  let plain = key.open_in_place(&mut pkt)?;
  assert_eq!(plain, payload);
  Ok(())
}
```

完全なコードは [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs/examples/basic.rs) を参照してください。

### `ObfsKey` とフレーム形式

- `ObfsKey::from_uuid(uuid)`：16バイトのセッションUUIDから、セッションルーティングID、タグシード、および乱数ソルトを派生します。
- `ObfsKey::peek_session_id(pkt)`：ペイロードを復号せずに20バイトのヘッダーから `session_id()` を復元します。
- `seal_in_place` / `seal_into`：`ihash` モードでは方向を区別するnonce、XORキーストリーム、および32ビットタグを生成します。`ObfsMode` でAEADが有効な場合、さらに `seal_aead_in_place`、`seal_aead256_in_place`、`seal_aegis_in_place` が提供されます。
- `open_in_place` / `open_shift`：セッションIDと32ビットタグを検証し、インプレースで難読化を解除します。
- `open_in_place_table`：上記の検証に加えて方向ビットと複数送信者向けリプレイ防止テーブルを追加します。サーバーが同一セッションのローミングパスに同一テーブルを再利用する場合に適しています。

### `ObfsLink` リンクラッパー

[mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) の `AsyncLink<B>` トレイトを実装：

- 送受信プロセスは、呼び出し元から返された `OwnedBuf` 内でインプレース処理と検証が完了し、追加のヒープバッファを割り当てません。
- `recv_meta_bytes` は `BytesMut` 上で直接インプレースデカプセルを行い、GROセグメントは同一の受信メモリを共有します。`try_recv_mmsg` はインプレース検証後、`RxMeta::head` と `buf_idx` を介してゼロコピーで渡します。
- `new_aead`、`new_aead256`、`new_aead256_shared`、`new_aegis` を介して、AES-128-GCM、共有ローテーションキーによる方向性AES-256-GCM、またはAEGIS-128Lを有効にでき、それぞれに対応する `open_aead_in_place`、`open_aead256_in_place`、`open_aegis_in_place` が提供されます。
- すべてのコンストラクタはデフォルトで方向検証と2048ビットのスライディングリプレイウィンドウを有効にします。リプレイテーブルは8つのsenderから必要に応じて拡張され、サーバー側のマルチパスおよびホールパンチング探査のファンアウトをカバーします。上位層で同等の検証が既に行われている場合に限り、`without_replay_guard` を用いて無効にします。
- すべてのコンストラクタは `getrandom` により各リンクに独立した23ビットの送信者IDを割り当て、同一セッション内の兄弟パスが nonce を再利用しないようにします。`with_tx_ctr` は下位40ビットのパケットシーケンス番号のみを上書きし、枯渇時は `mpath_link::Error::NonceExhausted` を返します。
- 下位層リンクの `send_many` および Linux GSO の一括送信機能を透過的に伝達します。

## パフォーマンス評価の詳細

${ ./bench/detail.md }
