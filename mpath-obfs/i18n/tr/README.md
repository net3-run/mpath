# `ihash` tabanlı paket karıştırma ve yeniden çoğaltma

`mpath-obfs`, çok yollu iletim için hafif akış karıştırma, etiket bütünlük doğrulaması ve paylaşılan portlarda `O(1)` oturum yönlendirmesi sağlar; [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) ile birlikte herhangi bir sıfır kopyalamalı asenkron bağlantıyı doğrudan sarmalayabilir.

Protokol, iki sabit paket başlığı sunar: `ihash` akış karıştırma modu 20 bayttır (`wire_sid(8) | nonce(8) | tag(4)`), AEAD modu (`Aes128Gcm` / `Aes256Gcm` / `Aegis128L`) ise 32 bayttır (ek olarak 16 baytlık bir kimlik doğrulama etiketi taşır). Her ikisi de paylaşılan sabit portlar altında `O(1)` oturum yeniden çoğaltmayı destekler.

## Performans karşılaştırması

${ ./bench/overview.md }

## Kullanım ve arayüz

```rust
//! `ObfsKey` ile yerinde paketleme, `O(1)` oturum tanıma ve yerinde paket açma işlemlerini gösterir.

use mpath_obfs::{OBFS_HDR_LEN, ObfsKey};

fn main() -> aok::Result<()> {
  let key = ObfsKey::from_uuid([0x42; 16]);
  let payload = b"hello mpath-obfs";

  let mut pkt = vec![0u8; OBFS_HDR_LEN + payload.len()];
  pkt[OBFS_HDR_LEN..].copy_from_slice(payload);

  // Metin verisini yerinde karıştırır ve ilk 20 bayta karıştırma başlığı ile doğrulama etiketini yazar
  let total = key.seal_in_place(true, 1, &mut pkt, payload.len())?;
  assert_eq!(total, pkt.len());

  // Paylaşılan port yeniden çoğaltıcısı, tam oturum durumunu tutmadan oturum kimliğini O(1) sürede çıkarabilir
  let peeked_sid = ObfsKey::peek_session_id(&pkt);
  assert_eq!(peeked_sid, Some(key.session_id()));

  // Etiketleri doğrular ve metin dilimini yerinde geri yükler
  let plain = key.open_in_place(&mut pkt)?;
  assert_eq!(plain, payload);
  Ok(())
}
```

Tam kod için [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs/examples/basic.rs) adresine bakın.

### `ObfsKey` ve çerçeve formatı

- `ObfsKey::from_uuid(uuid)`: 16 baytlık oturum UUID'sinden oturum yönlendirme kimliği, etiket tohumu ve rastgele tuz türetir.
- `ObfsKey::peek_session_id(pkt)`: Yükü şifre çözmeden 20 baytlık paket başlığından `session_id()` değerini geri yükler.
- `seal_in_place` / `seal_into`: `ihash` modunda yöne özgü nonce, XOR anahtar akışı ve 32 bitlik etiket oluşturur; `ObfsMode` AEAD'yi etkinleştirdiğinde ayrıca `seal_aead_in_place`, `seal_aead256_in_place` ve `seal_aegis_in_place` sağlar.
- `open_in_place` / `open_shift`: Oturum kimliğini ve 32 bitlik etiketi doğrulayarak karıştırmayı yerinde kaldırır.
- `open_in_place_table`: Yukarıdaki doğrulamalara yöne özgü bit ve çoklu gönderici yeniden oynatma tablosu ekler; sunucunun aynı oturum için gezinme yollarını tek bir tabloda yeniden kullanması için uygundur.

### `ObfsLink` bağlantı sarmalayıcısı

[mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) kütüphanesinin `AsyncLink<B>` arayüzünü uygular:

- Gönderme ve alma işlemleri, çağırıcı tarafından sağlanan `OwnedBuf` içinde yerinde gerçekleştirilir ve doğrulanır; ek yığın tamponu ayrılmaz.
- `recv_meta_bytes`, `BytesMut` üzerinde doğrudan yerinde paket açar; GRO parçaları aynı alma belleğini paylaşır; `try_recv_mmsg` yerinde doğrulama yaptıktan sonra `RxMeta::head` ve `buf_idx` aracılığıyla sıfır taşıma ile teslimat yapar.
- `new_aead`, `new_aead256`, `new_aead256_shared` ve `new_aegis` aracılığıyla AES-128-GCM, paylaşılan döngüsel anahtarlı yöne özgü AES-256-GCM veya AEGIS-128L etkinleştirilebilir; bunlara karşılık gelen `open_aead_in_place`, `open_aead256_in_place` ve `open_aegis_in_place` sağlanır.
- Tüm oluşturucular varsayılan olarak yöne özgü doğrulama ve 2048 bitlik kayan yeniden oynatma penceresini etkinleştirir; yeniden oynatma tablosu 8 göndericiden itibaren ihtiyaç duyuldukça büyür ve sunucunun çok yollu iletim ile delme keşfi fan-out'ını kapsar. Yalnızca üst katman zaten benzer bir doğrulama yapıyorsa `without_replay_guard` ile devre dışı bırakılmalıdır.
- Tüm oluşturucular, her bağlantı için `getrandom` aracılığıyla bağımsız 23 bitlik bir gönderici kimliği atayarak aynı oturumdaki kardeş yolların nonce'leri yeniden kullanmasını engeller; `with_tx_ctr` yalnızca alt 40 bitlik paket sıra numarasını yazar ve tükendiğinde `mpath_link::Error::NonceExhausted` döndürür.
- Alt katman bağlantının `send_many` ve Linux GSO toplu gönderme yeteneklerini şeffaf bir şekilde aktarır.

## Performans değerlendirme detayları

${ ./bench/detail.md }
