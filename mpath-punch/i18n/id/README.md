# Koordinasi NAT Traversal yang Tidak Bergantung pada Runtime

`mpath-punch` bertanggung jawab membuka dua jalur setelah NAT: menukar tipe NAT dan alamat kandidat dari kedua belah pihak, memilih strategi koneksi langsung, cone, symmetric, atau relay, lalu menyerahkan tautan yang dapat langsung digunakan oleh sesi setelah deteksi berhasil; saat UDP tidak tersedia, dapat beralih ke TCP simultaneous open.

Crate ini tidak menyentuh socket maupun clock; seluruh I/O dilakukan melalui `PunchHost`, dan seluruh signaling disuntikkan melalui `PunchSignal`. Oleh karena itu, satu set strategi yang sama dapat dijalankan pada runtime `hio` nyata di [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio), maupun pada simulator deterministik [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim).

## Penggunaan dan Antarmuka

```rust
//! Demonstrasi pemilihan strategi traversal berdasarkan tipe NAT kedua belah pihak, serta verifikasi paket deteksi traversal.

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // NAT cone menggunakan prediksi port sisi symmetric terhadap NAT symmetric yang dapat diprediksi
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // Paket deteksi berukuran tetap 32 byte, disertai magic dan checksum CRC32
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // Pihak lain membalas Pong dengan nonce miliknya
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

Kode lengkap tersedia di [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs).

### Pemilihan Strategi

`select_punch_method(local, remote)` mereduksi `NatType` kedua belah pihak menjadi `UdpNatClass` (`Open`, `Cone`, `EasySym`, `HardSym`, `Unknown`), lalu mencari `PunchMethod` dari tabel keputusan:

- `Direct`: kedua belah pihak berada di jaringan publik, terhubung langsung.
- `Cone`: salah satu pihak bersifat open atau keduanya bersifat cone.
- `SymToCone`: kombinasi cone dan symmetric.
- `BothEasySym`: kedua belah pihak memiliki NAT symmetric dengan langkah yang dapat diprediksi.
- `TcpSimOpen`: pemanggil memilih `TcpPuncher` secara terpisah saat jalur UDP tidak tersedia; tabel keputusan tidak akan mengembalikan nilai ini.
- `RelayOnly`: salah satu pihak tidak diketahui atau bersifat hard symmetric, sehingga hanya dapat menggunakan relay.

### `PunchProfile` dan Alamat Kandidat

`PunchProfile` membawa `nat`, langkah prediksi `stride`, `nonce` untuk penyelesaian konflik, serta hingga `MAX_CANDIDATE_CNT` buah `Candidate`. `Candidate` terdiri dari `LinkAddr`, prioritas, dan flag apakah alamat tersebut merupakan alamat refleksi. Crate ini mengimplementasikan `Encode` / `Decode`, sehingga dapat langsung dimasukkan ke dalam muatan pesan kontrol.

### `PunchPacket`

Paket deteksi berukuran tetap 32 byte; setelah magic dan versi, secara berurutan terdapat `kind` (`Ping` / `Pong`), `flag`, `session_token`, `sender_nonce`, `seq`, dan 4 byte terakhir berisi CRC32.

- `ping(session_token, sender_nonce, seq)` menghasilkan paket deteksi.
- `pong(local_nonce)` menghasilkan respons.
- `encode_to(buf)` menulis ke buffer dan mengembalikan panjangnya.
- `decode_verify(pkt)` memverifikasi panjang, magic, versi, dan CRC32.

### `PunchCoordinator`

Alur lengkap untuk mengoordinasikan satu kali traversal:

- `negotiate(signal, local, req_id)` menukar `PunchProfile`, menentukan `GlareRole` berdasarkan nilai `nonce`, lalu mengembalikan profil pihak jauh, metode yang dipilih, dan peran.
- `run_strategy(peer_key, role, ctx, strategy)` menjalankan strategi di bawah perlindungan backoff, blacklist, dan mutex mutual-exclusion untuk traversal symmetric, lalu mengembalikan `Vec<PunchedPath>`.

`resolve_glare` merupakan penyelesaian konflik simultaneous initiate yang deterministik. `PunchBackoff` melakukan backoff secara eksponensial berdasarkan jumlah kegagalan, `PunchBlacklist` memblokir pihak jauh untuk sementara setelah kegagalan berturut-turut, dan `SymPunchLock` memastikan hanya satu traversal symmetric berat yang berjalan pada satu waktu.

### Strategi Bawaan

- `ConePuncher`: mengirim deteksi dua arah setelah menukar alamat kandidat, cocok untuk NAT cone.
- `SymPuncher`: `sym_to_cone()` digunakan untuk kasus cone terhadap symmetric, sedangkan `both_easy_sym()` digunakan untuk kedua belah pihak yang symmetric dan dapat diprediksi; secara internal menggunakan `PortSpray` untuk menyebarkan paket di sekitar port yang diprediksi.
- `TcpPuncher`: menggunakan kembali port lokal yang sama untuk TCP simultaneous open dan memverifikasi koneksi.

Semuanya mengimplementasikan `PunchStrategy` dan menyediakan `method`, `signal_range`, `initiate`, serta `respond` yang dipanggil oleh `PunchCoordinator`.

### `PunchHost` dan `PunchSignal`

`PunchHost` mengabstraksikan I/O dan clock: mengalokasikan/membebaskan buffer, mengikat UDP, mengikat pool port, TCP simultaneous open, sleep, waktu saat ini, alamat refleksi, serta pengaturan TTL. Implementasi nyatanya terdapat pada `HioPunchHost` dan `ObfsPunchHost` di `mpath-hio`, sedangkan implementasi simulasi terdapat pada `SimPunchHost`.

`PunchSignal` hanya memerlukan pengiriman dan penerimaan `ControlMsg`. `CtlPunchSignal` dapat mengadaptasi `mpath_ctl::ControlChannel` apa pun menjadi saluran signaling.

### Crate Terkait

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): tipe dan langkah NAT.
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl): pesan kontrol dan saluran signaling.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): abstraksi tautan dan alamat.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio): Host socket nyata.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): Host deterministik dan simulasi NAT.
