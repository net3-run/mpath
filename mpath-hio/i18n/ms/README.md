# Lapisan penyesuai penghantaran multipati berdasarkan hio

`mpath-hio` menghubungkan sesi [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) sans-I/O ke runtime [hio](https://atomgit.com/net3/hio).

Tugas reactor memegang keadaan sesi, beberapa tugas penghantaran/resapan memacu pautan lapisan bawah, dan pihak pemanggil rentas benang berkomunikasi dengan reactor melalui pemegang sliv bersempadan. Crate ini hanya melakukan penyesuaian: kolam halaman zero-copy, pemikul UDP/TCP, pemuluaan berkongsi port dan host penebusan lubang, tanpa melaksanakan semula runtime dan penjadwalan hio.

## Perbandingan prestasi

${ ./bench/overview.md }

## Penggunaan dan antara muka

```rust
//! Contoh cara membangkitkan sesi multipati dwi-pautan UDP di atas runtime hio dan menghantar satu aliran.

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // Pelayan mengikat dua pautan UDP pada port 0, port sebenar diambil selepas accept
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // Klien mengikat dua pautan pada alamat yang sama, dan membina dua laluan simetri menggunakan alamat sebenar pelayan
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // Membuka satu aliran berurutan berkelajuan tinggi, selepas dihantar terus tutup arah tulis dengan FIN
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
    println!("Menerima {} bait", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

Kod lengkap terdapat di [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs).

### `SlabPage` dan `LocalSlabPool`

`SlabPage` ialah halaman boleh guna semula daripada arena setempat benang, `SLAB_CAP` ialah 2 KiB. Ia melaksanakan `mpath_link::OwnedBuf`, dan menggunakan kursor kepala untuk merekodkan ruang rizab:

- `clear` / `copy_from` / `try_copy_from`: guna semula blok memori yang sama untuk menulis semula kandungan.
- `reserve_head` / `advance` / `unadvance`: tambah dan kurangkan header pada pautan di tempat asal, tanpa memindah muatan.
- `prepare_for_rx` / `prepare_len`: susun atur panjang dan selang boleh tulis sebelum penerimaan.

`LocalSlabPool::new(prealloc)` memperuntukkan arena terlebih dahulu, `take` mengambil halaman lalai, `take_for(cap)` mengambil halaman terkecil yang dapat memuat `cap`, `SlabPage` dikembalikan segera ke kolam semasa `Drop`, `trim_idle_rss` mengembalikan halaman fizikal kepada sistem apabila melahu.

### Pemikul UDP dan TCP

`HioUdpLink` membungkus satu soket UDP yang telah dioptimumkan, melaksanakan `AsyncLink<SlabPage>`:

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`: soket tunggal atau kolam port bersusun.
- `bind_reuse_port`: kongsikan port yang sama untuk pekerja multi-teras, dibiarkan teras mengagihkan mengikut aliran.
- Semasa pembinaan, deteksi GSO dan `UDP_GRO` Linux; `with_mtu` mengatasi MTU laluan yang diumumkan.
- `set_ttl` tetapkan TTL IPv4 atau bilangan lompat IPv6, `set_ecn` togol tanda ECN keluar.

`TcpLink` menyediakan aliran boleh dipercayai berbingkai `[u16_be panjang | muatan]`, mengisytiharkan `LinkCaps::RELIABLE_STREAM` dan melalui pengepala rizab 2 bait serta `hio::buf::ByteBufMut` menyokong penghantaran dan penerimaan berbingkai tanpa salinan (juga menyediakan `recv_frame_bytes_mut` untuk terus mengeluarkan bingkai `BytesMut` yang boleh dikawal). `connect` menubuhkan pautan, `connect_reuse` dan `sim_open_reuse` menyokong pembukaan serentak TCP, `TcpListener::bind` dan `accept` menerima sambungan. `TcpError` dan `TcpResult` merangkum ralat.

### `HioMpConn` dan `HioMpListener`

`HioMpConn` ialah pemegang sambungan sesi tunggal, reactor lapisan bawah terus beroperasi sehingga ditutup:

- `connect(link_li, peer_addr_li, cfg)`: klien membuat panggilan, laluan dibina berpasangan mengikut `(link, peer_addr)`.
- `listen(link_li, cfg)`: pelayan membina sesi pada pautan yang telah diikat.
- `from_punched(role, path_li, cfg)`: guna terus `PunchedPath` yang diperoleh daripada penebusan lubang, kekalkan padanan satu-ke-satu antara setempat dan jauh.
- `handle()`: dapatkan `&MpShardHandle` pekerja rentas teras.
- `local_addr_li()`: alamat ikatan pautan lapisan bawah.
- `path_adder()` / `add_punched_path` / `add_punched_path_li`: tambah laluan secara panas ke sesi yang sedang berjalan.
- `path_delivered_li()` / `path_rx_byte_li()`: kumpul byte acked / RX secara berlaluan.
- `telemetry()`: pemegang bacaan telemetri tidak memegang.
- `into_handle()`: gunakan pemegang, ambil `MpShardHandle` untuk dipindah rentas benang.

`HioMpListener::plan(addr, port_cnt, cfg)` hanya merekodkan rancangan ikatan, pada masa `accept` ikat port dalam runtime hio dan kembalikan `HioMpConn<HioUdpLink>` pelayan; `plan_addr_li` boleh guna semula alamat yang ditentukan.

### Pemegang sesi bersama `MpSessionHandle`

`HioMpConn` dan `MuxSessionHandle` kedua-duanya menggunakan `Deref` untuk mengguna semula `MpSessionHandle`, kaedah aliran, datagram, gegaran dan statistik hanya dilaksanakan sekali:

- `open_stream` / `send` / `recv`: aliran boleh dipercayai.
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`: datagram tidak boleh dipercayai.
- `close`: penutupan anggun.
- `wait_established` / `is_established`: tunggu atau semak penyempurnaan gegaran.
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`: statistik dan potret laluan.
- `handle()`: dapatkan `MpShardHandle`.

### `MpShardHandle`

Pemegang bersempadan antara koteren rentas teras dan reactor, menyokong `send` / `recv` / `try_send` / `try_recv`, `open_stream`, `set_stream_class`, `switch_cc`, penghantaran/resapan datagram dan `close`. Ia mengelakkan membawa keluar keadaan sesi `Rc<RefCell<_>>` dari benang reactor.

### `HioMpMux` dan `MuxSessionHandle`

`HioMpMux` mengguna semula port UDP bersama dan satu port dengar TCP mengikut ID sesi tercampur:

- `new(udp_li, tcp_listener_li)`: mula pemulua berbilang saluran sebengang.
- `register(key, cfg)`: daftarkan sesi dengan `ObfsKey`, kembalikan `MuxSessionHandle`.
- `attach_udp_link` / `attach_tcp_link`: gantungkan pemikul rambatan atau undur ke sesi sedia ada.
- `unregister`, `has_session`, `session_cnt`, `udp_addr_li`, `udp_port_li`, `tcp_port_li`: pertanyaan rantaian pengurusan.
- `send_punch`: hantar pakej pendeteksi penebusan lubang yang telah dicampurkan dari soket UDP bersama.
- `dial_mux_tcp`: hubungi port dengar TCP bersama pihak lawan dan siapkan pengesahan.

`MuxSessionHandle` ialah pemegang sesi tunggal yang didaftarkan dalam `HioMpMux`:

- `session_id()`: nombor sesi pendaftaran.
- `path_cnt()`: bilangan laluan semasa yang didaftarkan melalui pemulua.
- Kaedah aliran, datagram, gegaran dan statistik yang lain menggunakan `Deref` untuk mengguna semula `MpSessionHandle`.

`mux_driver_cfg`, `mux_runtime_builder` dan `tcp_rx_cap` memberikan konfigurasi yang disyorkan untuk pelayan.

### Host penebusan lubang

`HioPunchHost` melaksanakan `PunchHost` dari [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), menyediakan ikatan UDP, kolam port, pembukaan serentak TCP, tidur dan jam, membolehkan strategi penebusan lubang beroperasi terus pada soket sebenar.

`ObfsPunchHost::new(key, dir_client)` membungkus satu lagi lapisan [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) di atasnya, membolehkan semua strategi penebusan lubang bekerja secara telus pada pautan tercampur; `new_aead256` menggunakan kekunci AES-256-GCM berarah.

### Crate berkaitan

- [hio](https://atomgit.com/net3/hio): runtime asimtonik berasaskan pengesahan pada lapisan bawah dan soket.
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core): mesin keadaan protokol multipati.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): abstraksi pautan dan trait penyangga.
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs): penyampuran dan pembungkusan AEAD.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): strategi penebusan lubang dan penyelarasan.

## Butiran penilaian prestasi

${ ./bench/detail.md }
