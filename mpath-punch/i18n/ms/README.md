# Penyelarasan Penembusan NAT yang Tidak Bergantung Masa Jalan

`mpath-punch` bertanggungjawab membuka kedua-dua laluan selepas NAT: menukar jenis NAT dan alamat calon antara kedua-dua pihak, memilih strategi sambungan terus, kon, simetri atau geganti, dan selepas pengesanan berjaya, menyerahkan pautan yang boleh terus diberikan kepada sesi; apabila UDP tidak tersedia, ia juga boleh beralih kepada TCP untuk pembukaan serentak.

Crate itu sendiri tidak menyentuh soket atau jam; semua I/O disalurkan melalui `PunchHost`, manakala semua isyarat disuntik melalui `PunchSignal`. Oleh itu, set strategi yang sama boleh dijalankan pada masa jalan `hio` sebenar dalam [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio), atau pada simulator deterministik [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim).

## Penggunaan dan Antara Muka

```rust
//! Demonstrasi pemilihan strategi penembusan berdasarkan jenis NAT kedua-dua pihak, serta pengesahan paket pengesanan penembusan.

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // NAT kon menggunakan ramalan port sisi simetri untuk NAT simetri yang boleh diramal
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // Paket pengesanan ditetapkan pada 32 bait, dengan magic dan semakan CRC32
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // Pihak lawan membalas Pong dengan nonce miliknya
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

Kod penuh boleh didapati di [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs).

### Pemilihan Strategi

`select_punch_method(local, remote)` meringkaskan `NatType` kedua-dua pihak kepada `UdpNatClass` (`Open`, `Cone`, `EasySym`, `HardSym`, `Unknown`), kemudian merujuk jadual keputusan untuk mendapatkan `PunchMethod`:

- `Direct`: kedua-dua pihak berada pada rangkaian awam, sambung terus.
- `Cone`: mana-mana satu pihak adalah terbuka atau kedua-dua pihak adalah kon.
- `SymToCone`: gabungan kon dan simetri.
- `BothEasySym`: kedua-dua pihak adalah NAT simetri dengan langkah yang boleh diramal.
- `TcpSimOpen`: pihak pemanggil memilih `TcpPuncher` secara berasingan apabila laluan UDP tidak tersedia; jadual keputusan tidak akan mengembalikannya.
- `RelayOnly`: mana-mana satu pihak tidak diketahui atau simetri tegar, hanya boleh menggunakan geganti.

### `PunchProfile` dan Alamat Calon

`PunchProfile` membawa `nat`, langkah ramalan `stride`, `nonce` untuk penyelesaian konflik, serta sehingga `MAX_CANDIDATE_CNT` `Candidate`. `Candidate` terdiri daripada `LinkAddr`, keutamaan, dan sama ada ia alamat pantulan. Ia melaksanakan `Encode` / `Decode`, dan boleh dimasukkan terus ke dalam muatan mesej kawalan.

### `PunchPacket`

Paket pengesanan tetap 32 bait; selepas magic dan versi, ia mengandungi `kind` (`Ping` / `Pong`), `flag`, `session_token`, `sender_nonce`, `seq`, dan 4 bait terakhir ialah CRC32.

- `ping(session_token, sender_nonce, seq)` menjana pengesanan.
- `pong(local_nonce)` menjana balasan.
- `encode_to(buf)` menulis dan mengembalikan panjang.
- `decode_verify(pkt)` mengesahkan panjang, magic, versi, dan CRC32.

### `PunchCoordinator`

Proses lengkap untuk menyelaraskan satu penembusan:

- `negotiate(signal, local, req_id)` menukar `PunchProfile`, menentukan `GlareRole` berdasarkan saiz `nonce`, dan mengembalikan profile pihak jauh, kaedah yang dipilih, serta peranan.
- `run_strategy(peer_key, role, ctx, strategy)` melaksanakan strategi di bawah perlindungan pengelakan, senarai hitam, dan kunci saling eksklusif untuk penembusan simetri, lalu mengembalikan `Vec<PunchedPath>`.

`resolve_glare` merupakan penyelesaian deterministik untuk pelancaran serentak. `PunchBackoff` melakukan pengelakan secara eksponen mengikut bilangan kegagalan, `PunchBlacklist` menyekat pihak lawan buat sementara waktu selepas kegagalan berturut-turut, manakala `SymPunchLock` memastikan hanya satu penembusan simetri berat dijalankan pada satu-satu masa.

### Strategi Terbina Dalam

- `ConePuncher`: selepas menukar alamat calon, ia menghantar pengesanan dua hala; sesuai untuk NAT kon.
- `SymPuncher`: `sym_to_cone()` digunakan untuk kon terhadap simetri, manakala `both_easy_sym()` digunakan untuk kedua-dua pihak simetri yang boleh diramal; ia menggunakan `PortSpray` secara dalaman untuk menyembur di sekitar port yang diramal.
- `TcpPuncher`: menggunakan semula port tempatan yang sama untuk pembukaan TCP serentak dan mengesahkan sambungan.

Semuanya melaksanakan `PunchStrategy`, menyediakan `method`, `signal_range`, `initiate`, dan `respond`, yang dipanggil oleh `PunchCoordinator`.

### `PunchHost` dan `PunchSignal`

`PunchHost` mengabstrakkan I/O dan jam: memperuntukkan/memulangkan penimbal, mengikat UDP, mengikat kumpulan port, pembukaan TCP serentak, tidur, masa semasa, alamat pantulan, dan tetapan TTL. Pelaksanaan sebenar boleh didapati dalam `HioPunchHost` dan `ObfsPunchHost` dalam `mpath-hio`, manakala pelaksanaan simulasi terdapat dalam `SimPunchHost`.

`PunchSignal` hanya memerlukan penghantaran dan penerimaan `ControlMsg`. `CtlPunchSignal` boleh menyesuaikan mana-mana `mpath_ctl::ControlChannel` menjadi saluran isyarat.

### Crate Berkaitan

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): jenis dan langkah NAT.
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl): mesej kawalan dan saluran isyarat.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): abstraksi pautan dan alamat.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：Hos soket sebenar.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim)：Hos deterministik dan simulasi NAT.
