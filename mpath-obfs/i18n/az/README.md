# `ihash` əsaslı paket qarışdırılması və demultiplexinq

`mpath-obfs` çoxyollu ötürülmə üçün yüngül axın qarışdırması, etiket bütövlüyü yoxlaması və paylaşılan portda `O(1)` sessiya marşrutlaşdırması təmin edir. [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) ilə birlikdə istənilən sıfır köçürməli asinkron kanalı birbaşa bürünmək olar.

Protokol iki növ sabit paket başlığı təqdim edir: `ihash` axın qarışdırma rejimi 20 baytdır (`wire_sid(8) | nonce(8) | tag(4)`), AEAD rejimi (`Aes128Gcm` / `Aes256Gcm` / `Aegis128L`) isə 32 baytdır (əlavə 16 bayt autentifikasiya etiketi daşıyır). Hər ikisi paylaşılan sabit portda `O(1)` sessiya demultiplexinqini dəstəkləyir.

## Performans müqayisəsi

${ ./bench/overview.md }

## İstifadə və interfeyslər

```rust
//! `ObfsKey` ilə yerində paketləmə, `O(1)` sessiya tanınması və yerində paket açma nümunəsi.

use mpath_obfs::{OBFS_HDR_LEN, ObfsKey};

fn main() -> aok::Result<()> {
  let key = ObfsKey::from_uuid([0x42; 16]);
  let payload = b"hello mpath-obfs";

  let mut pkt = vec![0u8; OBFS_HDR_LEN + payload.len()];
  pkt[OBFS_HDR_LEN..].copy_from_slice(payload);

  // Şifrli mətni yerində qarışdırır və ilk 20 bayta qarışdırma başlığını və yoxlama etiketini yazır
  let total = key.seal_in_place(true, 1, &mut pkt, payload.len())?;
  assert_eq!(total, pkt.len());

  // Paylaşılan port multipleksoru tam sessiya vəziyyətini saxlamadan sessiya identifikatorunu `O(1)` vaxtda çıxara bilir
  let peeked_sid = ObfsKey::peek_session_id(&pkt);
  assert_eq!(peeked_sid, Some(key.session_id()));

  // Etiketi yoxlayır və şifrli mətn dilimini yerində bərpa edir
  let plain = key.open_in_place(&mut pkt)?;
  assert_eq!(plain, payload);
  Ok(())
}
```

Tam kod [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs/examples/basic.rs) ünvanında mövcuddur.

### `ObfsKey` və çərçivə formatı

- `ObfsKey::from_uuid(uuid)`: 16 baytlıq sessiya UUID-sindən sessiya marşrutlaşdırma ID-sini, etiket toxumunu və təsadüfi ədəd duzunu törədir.
- `ObfsKey::peek_session_id(pkt)`: yükü şifrini açmadan 20 baytlıq paket başlığından `session_id()`-ni bərpa edir.
- `seal_in_place` / `seal_into`: `ihash` rejimində istiqamətə görə fərqlənən nonce, XOR açar axını və 32 bitlik etiket yaradır; `ObfsMode` AEAD-ı aktivləşdirdikdə əlavə olaraq `seal_aead_in_place`, `seal_aead256_in_place` və `seal_aegis_in_place` təmin edir.
- `open_in_place` / `open_shift`: sessiya ID-sini və 32 bitlik etiketi yoxlayaraq qarışdırmanı yerində aradan qaldırır.
- `open_in_place_table`: yuxarıdakı yoxlamalara istiqamət bitini və çoxgöndərənlili yenidən oynatma cədvəlini əlavə edir; eyni sessiyanın səyyar yolları üçün bir cədvəli paylaşan serverlərə uyğundur.

### `ObfsLink` kanal bürünməsi

[mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) üçün `AsyncLink<B>` xüsusiyyətini həyata keçirir:

- Qəbul və göndərmə prosesləri çağırıcı tərəfindən qaytarılan `OwnedBuf` daxilində yerində emal və yoxlama ilə tamamlanır, əlavə yığın buferi ayrılmır.
- `recv_meta_bytes` birbaşa `BytesMut` üzərində yerində paket açır; GRO seqmentləri eyni qəbul yaddaş blokunu paylaşır; `try_recv_mmsg` yerində yoxlamadan sonra `RxMeta::head` və `buf_idx` vasitəsilə sıfır köçürmə ilə təhvil verir.
- `new_aead`, `new_aead256`, `new_aead256_shared` və `new_aegis` vasitəsilə AES-128-GCM, paylaşılan dövrü açarlı istiqamətli AES-256-GCM və ya AEGIS-128L aktivləşdirilə bilər; müvafiq olaraq `open_aead_in_place`, `open_aead256_in_place` və `open_aegis_in_place` təmin olunur.
- Bütün konstruktörlər standart olaraq istiqamət yoxlamasını və 2048 bitlik sürüşən yenidən oynatma pəncərəsini aktivləşdirir; yenidən oynatma cədvəli 8 göndərəndən etibarən tələb üzrə genişlənərək serverin çoxyollu və delik açma aşkarlama fanoutunu əhatə edir. Yalnız yuxarı təbəqədə eyni yoxlama artıq aparıldıqda `without_replay_guard` vasitəsilə deaktiv edilir.
- Bütün konstruktörlər `getrandom` vasitəsilə hər kanal üçün müstəqil 23 bitlik göndərici ID-si təyin edir ki, eyni sessiyanın qardaş yolları eyni nonce-dan istifadə etməsin; `with_tx_ctr` yalnız aşağı 40 bitlik paket nömrəsini əvəz edir və nömrələr tükəndikdə `mpath_link::Error::NonceExhausted` qaytarır.
- Alt kanalların `send_many` və Linux GSO toplu göndərmə imkanlarını şəffaf şəkildə ötürür.

## Performans qiymətləndirməsinin təfərrüatları

${ ./bench/detail.md }
