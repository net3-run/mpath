# Pengaburan Paket dan Demultipleksasi Berbasis `ihash`

`mpath-obfs` menyediakan pengaburan aliran ringan, verifikasi integritas tag, serta perutean sesi `O(1)` pada port bersama untuk transmisi multipath. Dengan [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link), komponen ini dapat langsung membungkus tautan asinkron zero-copy apa pun.

Protokol ini menyediakan dua jenis header paket tetap: mode pengaburan aliran `ihash` berukuran 20 byte (`wire_sid(8) | nonce(8) | tag(4)`), sedangkan mode AEAD (`Aes128Gcm` / `Aes256Gcm` / `Aegis128L`) berukuran 32 byte (dengan tambahan tag otentikasi 16 byte). Keduanya mendukung demultipleksasi sesi `O(1)` pada port tetap yang digunakan bersama.

## Perbandingan Performa

${ ./bench/overview.md }

## Penggunaan dan Antarmuka

```rust
//! Menunjukkan pengemasan `ObfsKey` secara in-place, identifikasi sesi `O(1)`, serta pembongkaran secara in-place.

use mpath_obfs::{OBFS_HDR_LEN, ObfsKey};

fn main() -> aok::Result<()> {
  let key = ObfsKey::from_uuid([0x42; 16]);
  let payload = b"hello mpath-obfs";

  let mut pkt = vec![0u8; OBFS_HDR_LEN + payload.len()];
  pkt[OBFS_HDR_LEN..].copy_from_slice(payload);

  // Mengaburkan plaintext secara in-place dan menulis header pengaburan serta tag verifikasi pada 20 byte pertama
  let total = key.seal_in_place(true, 1, &mut pkt, payload.len())?;
  assert_eq!(total, pkt.len());

  // Multiplexer port bersama dapat mengekstrak identifikasi sesi secara O(1) tanpa perlu menyimpan status sesi lengkap
  let peeked_sid = ObfsKey::peek_session_id(&pkt);
  assert_eq!(peeked_sid, Some(key.session_id()));

  // Memverifikasi tag dan memulihkan irisan plaintext secara in-place
  let plain = key.open_in_place(&mut pkt)?;
  assert_eq!(plain, payload);
  Ok(())
}
```

Kode lengkap tersedia di [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs/examples/basic.rs).

### `ObfsKey` dan Format Frame

- `ObfsKey::from_uuid(uuid)`: menurunkan ID perutean sesi, seed tag, dan salt nonce dari UUID sesi 16 byte.
- `ObfsKey::peek_session_id(pkt)`: memulihkan `session_id()` dari header 20 byte tanpa mendekripsi payload.
- `seal_in_place` / `seal_into`: dalam mode `ihash`, menghasilkan nonce yang membedakan arah, aliran kunci XOR, dan tag 32 bit; saat `ObfsMode` mengaktifkan AEAD, tersedia pula `seal_aead_in_place`, `seal_aead256_in_place`, dan `seal_aegis_in_place`.
- `open_in_place` / `open_shift`: memverifikasi ID sesi dan tag 32 bit, lalu melakukan de-aburan secara in-place.
- `open_in_place_table`: menambahkan verifikasi bit arah dan tabel replay multi-pengirim ke verifikasi di atas, cocok untuk server yang menggunakan satu tabel bersama bagi jalur-jalur roaming dalam sesi yang sama.

### Pembungkus Tautan `ObfsLink`

Mengimplementasikan trait `AsyncLink<B>` dari [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link):

- Proses pengiriman dan penerimaan dilakukan secara in-place serta diverifikasi di dalam `OwnedBuf` yang dikembalikan oleh pemanggil, tanpa mengalokasikan buffer heap tambahan.
- `recv_meta_bytes` langsung melakukan pembongkaran secara in-place pada `BytesMut`, sehingga segmentasi GRO berbagi memori penerimaan yang sama; `try_recv_mmsg` memverifikasi secara in-place, lalu menyerahkannya tanpa perpindahan data melalui `RxMeta::head` dan `buf_idx`.
- Melalui `new_aead`, `new_aead256`, `new_aead256_shared`, dan `new_aegis`, dapat diaktifkan AES-128-GCM, AES-256-GCM terarah dengan kunci bersama yang diputar, atau AEGIS-128L, yang masing-masing didukung oleh `open_aead_in_place`, `open_aead256_in_place`, dan `open_aegis_in_place`.
- Semua konstruktor secara default mengaktifkan verifikasi arah dan jendela replay geser 2048 bit; tabel replay diperluas sesuai kebutuhan mulai dari 8 sender, mencakup fanout multipath dan deteksi hole punching di sisi server. Gunakan `without_replay_guard` untuk menonaktifkannya hanya jika lapisan atas sudah melakukan verifikasi serupa.
- Semua konstruktor menggunakan `getrandom` untuk mengalokasikan ID sender 23 bit yang independen bagi setiap tautan, sehingga jalur-jalur saudara dalam sesi yang sama tidak berbagi nonce; `with_tx_ctr` hanya menimpa 40 bit terendah dari nomor urut paket, dan saat habis akan mengembalikan `mpath_link::Error::NonceExhausted`.
- Meneruskan kemampuan pengiriman batch `send_many` dan Linux GSO dari tautan lapisan bawah.

## Detail evaluasi kinerja

${ ./bench/detail.md }
