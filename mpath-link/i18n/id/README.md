# Tautan datagram tanpa runtime

Mendefinisikan model tautan yang memisahkan implementasi socket dari lapisan transport: `LinkAddr` / `LinkMeta` mendeskripsikan alamat, MTU, dan kemampuan, sedangkan `AsyncLink` / `OwnedBuf` mendeskripsikan pengiriman-penerimaan asinkron dengan skema pengembalian kepemilikan.

Mesin multipath memilih tautan berdasarkan `LinkAddr`, lalu menentukan penanganan batch, GSO, ECN, dan penemuan MTU berdasarkan `LinkCaps`, tanpa perlu mengetahui apakah lapisan bawahnya UDP, TCP, relai, atau loopback memori.

Format wire diimplementasikan oleh [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec); driver asinkron dapat terhubung dengan [hio](https://atomgit.com/net3/hio).

## Penggunaan dan antarmuka

```rust
//! Demonstrasi pembuatan serta pengkodean dan pengodean balik `LinkAddr` dan `LinkMeta`.

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // Setelah dikodekan, dekode dari buffer yang sama; alamat seharusnya dipulihkan sepenuhnya
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // Saat mengikat tautan, isi informasi meta statis sekali saja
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

`LinkAddr` menggunakan tata letak terpadu untuk merepresentasikan berbagai alamat tautan: `kind`, `port_hint`, `ip` 16 byte (IPv4 disimpan sebagai `::ffff:a.b.c.d`), dan `scope_id`; pengodean panjang tetapnya `ADDR_WIRE_LEN` byte.

`unspec(kind)` menghasilkan alamat placeholder; `loopback_v4(port)` membuat alamat tautan loopback IPv4 `127.0.0.1` untuk pengujian dan tolok ukur loopback; `from_socket_addr` / `from_tcp_addr` membuatnya dari `SocketAddr`; `to_socket_addr` hanya mengembalikan hasil untuk alamat UDP/TCP; `is_v4_mapped` memeriksa awalan pemetaan IPv4.

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip` memeriksa apakah alamat dapat dirutekan secara global, dengan mengecualikan segmen jaringan privat, CGNAT, Fake-IP, loopback, link-local, dan alamat dokumentasi; `mpath-pubip` dan `mpath-doh` menggunakan mekanisme pemeriksaan yang sama.

`LinkMeta` adalah deskripsi yang tidak berubah setelah diikat: nomor tautan `id`, jenis `kind`, kemampuan `caps`, batas maksimum per paket `mtu`, jumlah segmen maksimum GSO `gso_max_seg`, dan alamat lokal `local`.

### Pengkodean dan pengodean balik IP opsional

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)` menggunakan penanda keluarga 1 byte (`0` / `4` / `6`) + 4/16 byte untuk mengodekan endpoint IPv4/IPv6 secara opsional, agar dapat digunakan kembali oleh pesan control-plane `bbb` dan `msync`.

### `LinkKind` dan `LinkCaps`

`LinkKind` mencakup `UdpV4` / `UdpV6` / `UdpDual`, `TcpV4` / `TcpV6` / `TcpDual`, `Relay`, `Overlay`, `InMemory`, dan `Custom`; `is_udp` / `is_tcp` / `is_socket` digunakan untuk percabangan.

`LinkCaps` adalah bit kemampuan `u16`:

- `BATCH_SEND` / `BATCH_RECV`: pengiriman dan penerimaan batch.
- `GSO` / `GRO`: offloading segmentasi saat mengirim dan agregasi saat menerima.
- `ECN`: dapat membaca dan menulis penanda ECN.
- `IPV6`: tautan IPv6.
- `LOCAL_ONLY`: hanya tersedia di mesin lokal.
- `RELIABLE_STREAM`: pembawa aliran andal dan terurut, melewati retransmisi tingkat paket dan kontrol kemacetan.
- `MULTIPLEX_RELAY`: format frame relai yang dapat dimultipleks.
- `MAY_FRAGMENT`: fragmentasi tidak dapat dijamin, sehingga penemuan MTU ke atas dilewati.

### `RxMeta`

Informasi meta saat penerimaan selesai: `len` jumlah byte valid, `src` alamat peer, `gso_seg` jumlah segmen agregasi, `ecn` bit ECN, `head` offset awal data plaintext, dan `buf_idx` indeks slot. `plain` membuat nilai default tanpa informasi offloading.

### `AsyncLink` dan `OwnedBuf`

`OwnedBuf` adalah abstraksi kepemilikan untuk buffer yang dikelola dalam pool: `as_slice` / `as_mut_slice`, `clear`, `copy_from`, `try_copy_from` (mengembalikan `false` jika kapasitas tidak mencukupi), `truncate`, `capacity`, serta opsional `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend`. `Vec<u8>` telah mengimplementasikan trait ini.

`AsyncLink<B: OwnedBuf>` tidak mengikat runtime, dan future yang dikembalikan tidak memiliki batasan `Send`:

- `meta`: mengembalikan `&LinkMeta`.
- `send_to(dst, buf)` / `recv_from(buf)`: setelah mengirim atau menerima, kembalikan buffer; mengembalikan `(hasil, buf)`.
- `recv_meta_from(buf)`: disertai `RxMeta`; `recv_meta_bytes` langsung menerima ke dalam `BytesMut`, dan untuk backend yang tidak mendukung akan mengembalikan `Unsupported`.
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`: jalur cepat nonblokir; `None` menandakan `WouldBlock` atau tidak didukung.
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`: memesan ruang kepala, mengemas di tempat, dan mengirim buffer yang sudah disiapkan.
