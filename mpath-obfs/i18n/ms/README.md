# Pengaburan dan penyahgunaan semula paket berasaskan `ihash`

`mpath-obfs` menyediakan pengaburan aliran ringan, pengesahan integriti label, serta penghalaan sesi `O(1)` pada port kongsi untuk penghantaran berbilang laluan; apabila digabungkan dengan [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) boleh membungkus sebarang pautan asinkron tanpa salinan secara langsung.

Protokol ini menyediakan dua jenis pengepala tetap: mod pengaburan aliran `ihash` berukuran 20 bait (`wire_sid(8) | nonce(8) | tag(4)`), manakala mod AEAD (`Aes128Gcm` / `Aes256Gcm` / `Aegis128L`) berukuran 32 bait (termasuk label pengesahan tambahan 16 bait). Kedua-duanya menyokong penyahgunaan semula sesi `O(1)` pada port kongsi yang tetap.

## Perbandingan prestasi

${ ./bench/overview.md }

## Penggunaan dan antara muka

```rust
//! Demonstrasi pembungkusan `ObfsKey` secara setempat, pengecaman sesi `O(1)`, dan penyahbungkusan secara setempat.

use mpath_obfs::{OBFS_HDR_LEN, ObfsKey};

fn main() -> aok::Result<()> {
  let key = ObfsKey::from_uuid([0x42; 16]);
  let payload = b"hello mpath-obfs";

  let mut pkt = vec![0u8; OBFS_HDR_LEN + payload.len()];
  pkt[OBFS_HDR_LEN..].copy_from_slice(payload);

  // Aburkan teks biasa secara setempat dan tulis pengepala terabur serta label pengesahan pada 20 bait pertama
  let total = key.seal_in_place(true, 1, &mut pkt, payload.len())?;
  assert_eq!(total, pkt.len());

  // Pengganda port kongsi boleh mengekstrak pengecam sesi secara O(1) tanpa perlu menyimpan status sesi yang lengkap
  let peeked_sid = ObfsKey::peek_session_id(&pkt);
  assert_eq!(peeked_sid, Some(key.session_id()));

  // Sahkan label dan pulihkan hirisan teks biasa secara setempat
  let plain = key.open_in_place(&mut pkt)?;
  assert_eq!(plain, payload);
  Ok(())
}
```

Kod penuh boleh didapati di [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs/examples/basic.rs).

### `ObfsKey` dan format bingkai

- `ObfsKey::from_uuid(uuid)`: menerbitkan ID penghalaan sesi, benih label, dan garam nombor rawak daripada UUID sesi 16 bait.
- `ObfsKey::peek_session_id(pkt)`: memulihkan `session_id()` daripada pengepala 20 bait tanpa menyahsulit muatan.
- `seal_in_place` / `seal_into`: dalam mod `ihash`, menjana nonce yang membezakan arah, aliran kunci XOR, dan label 32 bit; apabila `ObfsMode` mengaktifkan AEAD, ia turut menyediakan `seal_aead_in_place`, `seal_aead256_in_place`, dan `seal_aegis_in_place`.
- `open_in_place` / `open_shift`: mengesahkan ID sesi dan label 32 bit, lalu menyahaburkan data secara setempat.
- `open_in_place_table`: menambah bit arah dan jadual ulangan berbilang penghantar kepada pengesahan di atas, sesuai untuk pelayan yang menggunakan satu jadual bagi laluan roaming sesi yang sama.

### Pembungkus pautan `ObfsLink`

Melaksanakan ciri `AsyncLink<B>` bagi [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link):

- Proses penghantaran dan penerimaan diselesaikan serta disahkan secara setempat dalam `OwnedBuf` yang dikembalikan oleh pemanggil, tanpa memperuntukkan penimun heap tambahan.
- `recv_meta_bytes` menyahbungkus secara terus pada `BytesMut` secara setempat, dengan segmen GRO berkongsi blok memori penerimaan yang sama; `try_recv_mmsg` mengesahkan secara setempat, kemudian menyerahkan data tanpa pemindahan melalui `RxMeta::head` dan `buf_idx`.
- Melalui `new_aead`, `new_aead256`, `new_aead256_shared`, dan `new_aegis`, AES-128-GCM, AES-256-GCM berarah dengan kunci pusingan kongsi, atau AEGIS-128L boleh diaktifkan, dan ia turut menyediakan `open_aead_in_place`, `open_aead256_in_place`, serta `open_aegis_in_place` yang sepadan.
- Semua pembina mengaktifkan pengesahan arah dan tetingkap ulangan gelongsor 2048 bit secara lalai; jadual ulangan berkembang mengikut keperluan bermula daripada 8 penghantar, meliputi laluan berbilang dan penyebaran pengesanan lubang bagi pelayan. `without_replay_guard` hanya digunakan untuk mematikannya apabila lapisan atas telah melakukan pengesahan yang sepadan.
- Semua pembina menggunakan `getrandom` untuk memperuntukkan ID penghantar 23 bit yang berasingan bagi setiap pautan, supaya laluan adik-beradik dalam sesi yang sama tidak berkongsi nonce; `with_tx_ctr` hanya menulis semula 40 bit terendah nombor urutan paket, dan apabila habis, ia mengembalikan `mpath_link::Error::NonceExhausted`.
- Teruskan keupayaan penghantaran berkelompok `send_many` dan Linux GSO pada pautan lapisan bawah.

## Perincian penilaian prestasi

${ ./bench/detail.md }
