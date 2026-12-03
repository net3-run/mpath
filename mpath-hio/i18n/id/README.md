# Lapisan Adaptasi Transfer Multi-Jalur Berbasis hio

`mpath-hio` menghubungkan sesi [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) yang sans-I/O ke runtime [hio](https://atomgit.com/net3/hio).

Satu tugas reactor memegang status sesi, beberapa tugas kirim-terima menggerakkan link bawah, pemanggil lintas-thread berkomunikasi dengan reactor melalui handle shard yang terikat. Crate ini hanya melakukan adaptasi: pool halaman zero-copy, pembawa UDP/TCP, multiplexing port bersama, dan host punch-through, tanpa mengimplementasikan ulang runtime dan penjadwalan hio.

## Perbandingan Performa

${ ./bench/overview.md }

## Penggunaan dan Antarmuka

```rust
//! Demonstrasi membangun sesi multi-jalur UDP dual-link di atas runtime hio dan mengirim satu stream.

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // Server mengikat dua link UDP di port 0, port baru benar-benar diduduki setelah accept
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // Klien mengikat dua link di alamat yang sama, dan membangun dua jalur simetris berdasarkan alamat aktual server
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // Membuka satu stream berurutan berkecepatan tinggi, setelah mengirim langsung menutup arah tulis dengan FIN
    let stream = client
      .handle()
      .open_stream(StreamClass::Highspeed, true)
      .await?;
    client
      .handle()
      .send(stream, Bytes::from_static(b"hello mpath-hio"), true)
      .await?;

    let chunk = server
      .handle()
      .recv()
      .await
      .ok_or_else(|| io::Error::other("no chunk"))?;
    println!("Menerima {} byte", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

Kode lengkap dapat dilihat di [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs).

### `SlabPage` dan `LocalSlabPool`

`SlabPage` adalah halaman yang dapat digunakan ulang dari arena lokal-thread, `SLAB_CAP` sebesar 2 KiB. Mengimplementasikan `mpath_link::OwnedBuf`, dan menggunakan kursor kepala untuk mencatat ruang cadangan:

- `clear` / `copy_from` / `try_copy_from`: menulis ulang konten dengan memblock memori yang sama.
- `reserve_head` / `advance` / `unadvance`: menambah dan menghapus header secara in-place di link, tanpa memindahkan payload.
- `prepare_for_rx` / `prepare_len`: mengatur panjang dan interval yang dapat ditulis sebelum menerima.

`LocalSlabPool::new(prealloc)` mengalokasikan arena secara prealokasi, `take` mengambil halaman default, `take_for(cap)` mengambil halaman terkecil yang mampu menampung `cap`, `SlabPage` segera dikembalikan ke pool saat `Drop`, dan `trim_idle_rss` mengembalikan halaman fisik ke sistem saat idle.

### Pembawa UDP dan TCP

`HioUdpLink` membungkus socket UDP yang telah dioptimalkan, mengimplementasikan `AsyncLink<SlabPage>`:

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`: satu socket atau pool port berurutan.
- `bind_reuse_port`: berbagi port yang sama untuk worker multi-core, diserahkan ke kernel untuk distribusi berdasarkan aliran.
- Saat konstruksi, mendeteksi GSO dan `UDP_GRO` Linux; `with_mtu` menimpa MTU jalur yang diumumkan.
- `set_ttl` mengatur TTL IPv4 atau hop count IPv6, `set_ecn` menoggle penanda ECN keluar.

`TcpLink` menyediakan aliran andal dengan framing `[u16_be panjang | payload]`, mendeklarasikan `LinkCaps::RELIABLE_STREAM` dan mendukung pengiriman/penerimaan framing zero-copy melalui header cadangan 2 byte serta `hio::buf::ByteBufMut` (juga menyediakan `recv_frame_bytes_mut` untuk langsung memotong frame `BytesMut` yang dapat dikendalikan). `connect` membangun koneksi, `connect_reuse` dan `sim_open_reuse` mendukung TCP simultaneous open, `TcpListener::bind` dan `accept` menerima koneksi. `TcpError` dan `TcpResult` merangkum error.

### `HioMpConn` dan `HioMpListener`

`HioMpConn` adalah handle koneksi sesi tunggal, reactor bawah terus berjalan hingga ditutup:

- `connect(link_li, peer_addr_li, cfg)`: klien melakukan dial, jalur dibangun berpasangan berdasarkan `(link, peer_addr)`.
- `listen(link_li, cfg)`: server membangun sesi di link yang telah diikat.
- `from_punched(role, path_li, cfg)`: menggunakan `PunchedPath` hasil punch-through langsung, menjaga korespondensi satu-ke-satu antara lokal dan remote.
- `handle()`: memperoleh `&MpShardHandle` untuk worker lintas-core.
- `local_addr_li()`: alamat ikatan link bawah.
- `path_adder()` / `add_punched_path` / `add_punched_path_li`: menambahkan jalur secara hot ke sesi yang sedang berjalan.
- `path_delivered_li()` / `path_rx_byte_li()`: akumulasi byte acked / RX per jalur.
- `telemetry()`: handle pembacaan telemetry non-possessing.
- `into_handle()`: mengonsumsikan handle, mengambil `MpShardHandle` untuk pemindahan lintas-thread.

`HioMpListener::plan(addr, port_cnt, cfg)` hanya mencatat rencana pengikatan, saat `accept` port diikat dalam runtime hio dan mengembalikan `HioMpConn<HioUdpLink>` sisi server; `plan_addr_li` dapat menggunakan ulang alamat yang ditentukan.

### Handle Sesi Bersama `MpSessionHandle`

`HioMpConn` dan `MuxSessionHandle` keduanya menggunakan `Deref` untuk mereuse `MpSessionHandle`, metode stream, datagram, handshake, dan statistik hanya diimplementasikan sekali:

- `open_stream` / `send` / `recv`: aliran andal.
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`: datagram tak-andal.
- `close`: penutupan anggun.
- `wait_established` / `is_established`: menunggu atau memeriksa selesainya handshake.
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`: statistik dan snapshot jalur.
- `handle()`: memperoleh `MpShardHandle`.

### `MpShardHandle`

Handle terbatas antara koresoutine lintas-core dan reactor, mendukung `send` / `recv` / `try_send` / `try_recv`, `open_stream`, `set_stream_class`, `switch_cc`, kirim-terima datagram, dan `close`. Menghindari membawa status sesi `Rc<RefCell<_>>` keluar dari thread reactor.

### `HioMpMux` dan `MuxSessionHandle`

`HioMpMux` mereuse port UDP bersama dan satu port TCP listener berdasarkan ID sesi ter-obfuscate:

- `new(udp_li, tcp_listener_li)`: memulai multiplexer single-thread.
- `register(key, cfg)`: mendaftar sesi dengan `ObfsKey`, mengembalikan `MuxSessionHandle`.
- `attach_udp_link` / `attach_tcp_link`: menempelkan pembawa roaming atau fallback ke sesi yang ada.
- `unregister`, `has_session`, `session_cnt`, `udp_addr_li`, `udp_port_li`, `tcp_port_li`: kueri sisi manajemen.
- `send_punch`: mengirimkan paket probe punch-through yang sudah di-obfuscate dari socket UDP bersama.
- `dial_mux_tcp`: melakukan dial ke port TCP listener bersama di sisi seberang dan menyelesaikan autentikasi.

`MuxSessionHandle` adalah handle sesi tunggal yang terdaftar di dalam `HioMpMux`:

- `session_id()`: nomor sesi yang terdaftar.
- `path_cnt()`: jumlah jalur saat ini yang terdaftar melalui multiplexer.
- Metode stream, datagram, handshake, dan statistik lainnya menggunakan `Deref` untuk mereuse `MpSessionHandle`.

`mux_driver_cfg`, `mux_runtime_builder`, dan `tcp_rx_cap` memberikan konfigurasi yang direkomendasikan untuk server.

### Host Punch-Through

`HioPunchHost` mengimplementasikan `PunchHost` dari [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), menyediakan pengikatan UDP, pool port, TCP simultaneous open, sleep, dan clock, sehingga strategi punch-through dapat berjalan langsung di atas socket asli.

`ObfsPunchHost::new(key, dir_client)` membungkus satu lapisan [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) di atasnya, memungkinkan semua strategi punch-through bekerja secara transparan di link ter-obfuscate; `new_aead256` menggunakan kunci AES-256-GCM yang bersifat directional.

### Crate Terkait

- [hio](https://atomgit.com/net3/hio): runtime asinkron completion-based dan socket di lapisan bawah.
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core): mesin status protokol multi-jalur.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): abstraksi link dan trait buffer.
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs): pembungkus obfuscation dan AEAD.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): strategi dan koordinasi punch-through.

## Rincian Evaluasi Performa

${ ./bench/detail.md }
