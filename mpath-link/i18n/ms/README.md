# Tiada pautan datagram masa jalan

Mentakrifkan model pautan untuk lapisan pengangkutan yang dinyahgandingkan daripada pelaksanaan soket: `LinkAddr` / `LinkMeta` menerangkan alamat, MTU dan keupayaan, manakala `AsyncLink` / `OwnedBuf` menerangkan penghantaran dan penerimaan asinkronus dengan pemulangan pemilikan.

Enjin berbilang laluan memilih pautan berdasarkan `LinkAddr`, dan menentukan pemprosesan berkelompok, GSO, ECN serta penerokaan MTU berdasarkan `LinkCaps`, tanpa perlu mengetahui sama ada lapisan bawahnya ialah UDP, TCP, geganti atau gelung balik memori.

Format wayar dilaksanakan oleh [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec); pemacu asinkronus boleh disambungkan kepada [hio](https://atomgit.com/net3/hio).

## Penggunaan dan antara muka

```rust
//! Menunjukkan pembinaan serta pengekodan dan penyahkodan ulang-alik bagi `LinkAddr` dan `LinkMeta`.

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // Selepas pengekodan, nyahkod daripada penimbal yang sama; alamat sepatutnya dipulihkan sepenuhnya
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // Semasa mengikat pautan, maklumat meta statik diisi sekali gus
  let meta = LinkMeta {
    id: LinkId(1),
    kind: LinkKind::UdpV4,
    caps: LinkCaps::BATCH_SEND | LinkCaps::BATCH_RECV,
    mtu: 1472,
    gso_max_seg: 1,
    local: addr,
  };
  assert!(meta.kind.is_udp());
  Ok(())
}
```

### `LinkAddr` dan `LinkMeta`

`LinkAddr` menggunakan susun atur seragam untuk mewakili pelbagai alamat pautan: `kind`, `port_hint`, `ip` 16 bait (IPv4 disimpan sebagai `::ffff:a.b.c.d`) dan `scope_id`; pengekodan panjang tetapnya ialah `ADDR_WIRE_LEN` bait.

`unspec(kind)` menjana alamat pemegang tempat; `loopback_v4(port)` membina alamat pautan gelung balik IPv4 `127.0.0.1` untuk ujian dan penanda aras gelung balik; `from_socket_addr` / `from_tcp_addr` membina daripada `SocketAddr`; `to_socket_addr` hanya mengembalikan hasil untuk alamat UDP/TCP; `is_v4_mapped` menentukan awalan pemetaan IPv4.

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip` menentukan sama ada alamat boleh dihalakan secara global, dengan mengecualikan segmen rangkaian peribadi, CGNAT, Fake-IP, gelung balik, pautan setempat dan alamat dokumentasi; `mpath-pubip` dan `mpath-doh` menggunakan semula set semakan ini.

`LinkMeta` ialah deskriptor yang tidak berubah selepas diikat: nombor pautan `id`, jenis `kind`, keupayaan `caps`, had maksimum satu paket `mtu`, bilangan segmen maksimum GSO `gso_max_seg` dan alamat setempat `local`.

### Pengekodan dan penyahkodan IP pilihan

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)` menggunakan penanda keluarga 1 bait (`0` / `4` / `6`) + pengekodan alamat 4/16 bait untuk mengekod titik akhir IPv4/IPv6 secara pilihan, bagi digunakan semula oleh mesej satah kawalan `bbb` dan `msync`.

### `LinkKind` dan `LinkCaps`

`LinkKind` merangkumi `UdpV4` / `UdpV6` / `UdpDual`, `TcpV4` / `TcpV6` / `TcpDual`, `Relay`, `Overlay`, `InMemory` dan `Custom`; `is_udp` / `is_tcp` / `is_socket` digunakan untuk percabangan.

`LinkCaps` ialah bit keupayaan `u16`:

- `BATCH_SEND` / `BATCH_RECV`: penghantaran dan penerimaan berkelompok.
- `GSO` / `GRO`: pembebanan segmen penghantaran dan pengagregatan penerimaan.
- `ECN`: penanda ECN boleh dibaca dan ditulis.
- `IPV6`: pautan IPv6.
- `LOCAL_ONLY`: hanya tersedia pada mesin setempat.
- `RELIABLE_STREAM`: pembawa aliran boleh dipercayai dan teratur, melangkau penghantaran semula peringkat paket dan kawalan kesesakan.
- `MULTIPLEX_RELAY`: format bingkai pemultipleksan geganti.
- `MAY_FRAGMENT`: fragmentasi tidak dapat dijamin, jadi penerokaan MTU ke atas dilangkau.

### `RxMeta`

Meta penyelesaian penerimaan: `len` bilangan bait sah, `src` alamat pihak jauh, `gso_seg` bilangan segmen diagregatkan, `ecn` bit ECN, `head` ofset permulaan teks biasa dan `buf_idx` indeks slot. `plain` membina nilai lalai tanpa maklumat pembebanan.

### `AsyncLink` dan `OwnedBuf`

`OwnedBuf` ialah abstraksi pemilikan penimbal terkumpul: `as_slice` / `as_mut_slice`, `clear`, `copy_from`, `try_copy_from` (mengembalikan `false` jika kapasiti tidak mencukupi), `truncate`, `capacity`, serta pilihan `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend`. `Vec<u8>` telah melaksanakan ciri ini.

`AsyncLink<B: OwnedBuf>` tidak mengikat masa jalan, dan future yang dikembalikan tidak mempunyai kekangan `Send`:

- `meta`: mengembalikan `&LinkMeta`.
- `send_to(dst, buf)` / `recv_from(buf)`: selepas penghantaran atau penerimaan, pulangkan penimbal; mengembalikan `(hasil, buf)`.
- `recv_meta_from(buf)`: disertakan dengan `RxMeta`; `recv_meta_bytes` menerima terus ke dalam `BytesMut`, dan bahagian belakang yang tidak menyokongnya mengembalikan `Unsupported`.
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`: laluan pantas tanpa sekatan, `None` menandakan `WouldBlock` atau tidak disokong.
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`: menempah ruang kepala, membungkus di tempat dan menghantar penimbal yang telah disediakan.
