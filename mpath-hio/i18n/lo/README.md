# ຊັ້ນປັບຕົວສຳລັບການສົ່ງຂໍ້ມູນຫຼາຍເສັ້ນທາງໂດຍອີງໃສ່ hio

`mpath-hio` ເຊື່ອມຕໍ່ເຊຊັນ [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) ແບບ sans-I/O ເຂົ້າກັບ runtime ຂອງ [hio](https://atomgit.com/net3/hio).

ໜ້າທີ່ reactor ໜຶ່ງຮັກສາສະຖານະຂອງເຊຊັນ, ໜ້າທີ່ຮັບ-ສົ່ງຫຼາຍໜ້າທີ່ຂັບເຄື່ອນເສັ້ນທາງພື້ນຖານ, ຜູ້ເອີ້ນໃຊ້ຂ້າມ thread ສື່ສານກັບ reactor ຜ່ານ handle ຂອງຊິ້ນຂໍ້ມູນທີ່ມີຂອບເຂດຈຳກັດ. crate ນີ້ເຮັດພຽງການປັບຕົວ: ສະລອຍ page pool ແບບ zero-copy, ຕົວພາ UDP/TCP, ການໃຊ້ port ຮ່ວມກັນແບບ multiplex ແລະ ເປັນ host ຂອງ hole punching, ບໍ່ໄດ້ສ້າງ runtime ແລະ ການຈັດຕາຕະລາງຂອງ hio ຄືນໃໝ່.

## ການປຽບທຽບປະສິດທິພາບ

${ ./bench/overview.md }

## ການໃຊ້ງານ ແລະ ອິນເຕີເຟດ

```rust
//! ສາທິດການສ້າງເຊຊັນ UDP ຫຼາຍເສັ້ນທາງແບບສອງເສັ້ນທາງເທິງ runtime ຂອງ hio ແລະ ສົ່ງຂໍ້ມູນໜຶ່ງສາຍ.

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // ເຊີບເວີ bind ເສັ້ນທາງ UDP ສອງເສັ້ນຢູ່ port 0, ຫຼັງຈາກ accept ແລ້ວຈຶ່ງຈະຄອບຄອງ port ແທ້
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // ເຄລຽນ bind ເສັ້ນທາງສອງເສັ້ນທີ່ຢູ່ດຽວກັນ, ແລະ ສ້າງເສັ້ນທາງສອງເສັ້ນແບບສົມມາດໂດຍໃຊ້ທີ່ຢູ່ຕົວຈິງຂອງເຊີບເວີ
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // ເປີດຂໍ້ມູນສາຍໜຶ່ງແບບມີລຳດັບຄວາມໄວສູງ, ຫຼັງຈາກສົ່ງແລ້ວປິດທິດທາງການຂຽນດ້ວຍ FIN ທັນທີ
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
    println!("ໄດ້ຮັບ {} ໄບຕ໌", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

ເບິ່ງລະຫັດເຕັມທີ່ [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs)。

### `SlabPage` ແລະ `LocalSlabPool`

`SlabPage` ແມ່ນໜ້າທີ່ນຳມາໃຊ້ຄືນໄດ້ຈາກ arena ທ້ອງຖິ່ນຂອງ thread，`SLAB_CAP` ແມ່ນ 2 KiB。ມັນປະຕິບັດ `mpath_link::OwnedBuf` ແລະໃຊ້ cursor ສ່ວນຫົວເພື່ອບັນທຶກພື້ນທີ່ທີ່ຈອງໄວ້：

- `clear` / `copy_from` / `try_copy_from`：ນຳໃຊ້ຫນ່ວຍຄວາມຈຳດຽວກັນຄືນເພື່ອຂຽນເນື້ອໃນຄືນໃໝ່。
- `reserve_head` / `advance` / `unadvance`：ເພີ່ມຫົວ ແລະ ລຶບຫົວຢູ່ກັບທີ່ໃນລິ້ງ ໂດຍບໍ່ຍ້າຍ payload。
- `prepare_for_rx` / `prepare_len`：ຈັດລະບຽບຄວາມຍາວ ແລະ ຊ່ວງທີ່ຂຽນໄດ້ ກ່ອນຮັບ。

`LocalSlabPool::new(prealloc)` ຈອງ arena ໄວ້ລ່ວງໜ້າ，`take` ເອົາໜ້າເລີ່ມຕົ້ນ，`take_for(cap)` ເອົາໜ້ານ້ອຍທີ່ສຸດທີ່ຮອງຮັບ `cap` ໄດ້，`SlabPage` ຈະຄືນສູ່ pool ທັນທີເມື່ອ `Drop`，`trim_idle_rss` ຄືນໜ້າຟີຊິກໃຫ້ລະບົບເມື່ອວ່າງ。

### ຕົວຮອງຮັບ UDP ແລະ TCP

`HioUdpLink` ຫໍ່ UDP socket ທີ່ປັບແຕ່ງແລ້ວ，ປະຕິບັດ `AsyncLink<SlabPage>`：

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`：socket ດຽວ ຫຼື pool ພອດແບບລຳດັບ。
- `bind_reuse_port`: ເພື່ອແບ່ງປັນພອດດຽວກັນໃຫ້ worker ຫຼາຍແກນ, ມອບໃຫ້ເຄີເນລແຈກຢາຍຕາມສະຕຣີມ.
- ກວດຫາ GSO ແລະ `UDP_GRO` ຂອງ Linux ຕອນສ້າງ; `with_mtu` ປັບທັບ path MTU ທີ່ປະກາດ.
- `set_ttl` ຕັ້ງ IPv4 TTL ຫຼືຈຳນວນ hop ຂອງ IPv6, `set_ecn` ສະຫຼັບການໝາຍ ECN ຂາອອກ.

`TcpLink` ໃຫ້ສະຕຣີມທີ່ໜ້າເຊື່ອຖືແບບແບ່ງເຟຣມ `[u16_be ຄວາມຍາວ | payload]`, ປະກາດ `LinkCaps::RELIABLE_STREAM` ແລະຮອງຮັບການສົ່ງ-ຮັບແບບແບ່ງເຟຣມຜ່ານຫົວຈອງ 2 ໄບຕ໌ ແລະ buffer ປັບຕົວ zero-copy `BytesMut` (ມີ `recv_frame_bytes_mut` ໃຫ້ຕັດເຟຣມ `BytesMut` ທີ່ຄວບຄຸມໄດ້ໂດຍກົງ). `connect` ສ້າງລິ້ງ, `connect_reuse` ແລະ `sim_open_reuse` ຮອງຮັບ TCP simultaneous open, `TcpListener::bind` ແລະ `accept` ຮັບການເຊື່ອມຕໍ່. `TcpError` ແລະ `TcpResult` ລວມຂໍ້ຜິດພາດ.

### `HioMpConn` ແລະ `HioMpListener`

`HioMpConn` ແມ່ນ handle ການເຊື່ອມຕໍ່ສຳລັບເຊສຊັນດຽວ, reactor ຊັ້ນລຸ່ມຈະແລ່ນຕໍ່ໄປຈົນກວ່າຈະປິດ:

- `connect(link_li, peer_addr_li, cfg)`: ຝ່າຍ client ໂທອອກ, ເສັ້ນທາງຖືກສ້າງເປັນຄູ່ຕາມ `(link, peer_addr)`.
- `listen(link_li, cfg)`: ຝ່າຍ server ສ້າງເຊສຊັນເທິງລິ້ງທີ່ bind ແລ້ວ.
- `from_punched(role, path_li, cfg)`: ໃຊ້ `PunchedPath` ທີ່ໄດ້ຈາກການເຈາະຮູໂດຍກົງ, ຮັກສາການຈັບຄູ່ແບບໜຶ່ງຕໍ່ໜຶ່ງລະຫວ່າງທ້ອງຖິ່ນກັບປາຍທາງໄກ.
- `handle()`: ຂໍ `&MpShardHandle` ຂອງ worker ຂ້າມແກນ.
- `local_addr_li()`: ທີ່ຢູ່ທີ່ bind ຂອງລິ້ງຊັ້ນລຸ່ມ.
- `path_adder()` / `add_punched_path` / `add_punched_path_li`: ເພີ່ມເສັ້ນທາງແບບ hot ໃສ່ເຊສຊັນທີ່ກຳລັງແລ່ນຢູ່.
- `path_delivered_li()` / `path_rx_byte_li()`: ສະສົມໄບຕ໌ acked / RX ແຍກຕາມແຕ່ລະເສັ້ນທາງ.
- `telemetry()`: handle ອ່ານ telemetry ແບບບໍ່ຄອບຄອງ.
- `into_handle()`: ບໍລິໂພກ handle, ດຶງ `MpShardHandle` ອອກເພື່ອຍ້າຍຂ້າມກະທູ້.

`HioMpListener::plan(addr, port_cnt, cfg)` ພຽງແຕ່ບັນທຶກແຜນການ bind, ຕອນ `accept` ຈະ bind ພອດພາຍໃນ runtime ຂອງ hio ແລະສົ່ງຄືນ `HioMpConn<HioUdpLink>` ຝ່າຍ server; `plan_addr_li` ສາມາດໃຊ້ທີ່ຢູ່ທີ່ກຳນົດຄືນໄດ້.

### handle ເຊສຊັນທີ່ແບ່ງປັນ `MpSessionHandle`

`HioMpConn` ແລະ `MuxSessionHandle` ຕ່າງກໍ່ໃຊ້ `MpSessionHandle` ຄືນຜ່ານ `Deref`, ວິທີການສຳລັບ stream, datagram, handshake ແລະສະຖິຕິຖືກ implement ພຽງຄັ້ງດຽວ:

- `open_stream` / `send` / `recv`: ສະຕຣີມທີ່ໜ້າເຊື່ອຖື.
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`: ເດຕາກຣາມທີ່ບໍ່ໜ້າເຊື່ອຖື.
- `close`: ປິດແບບ graceful.
- `wait_established` / `is_established`: ລໍຖ້າ ຫຼື ກວດສອບວ່າການ handshak ສຳເລັດແລ້ວ.
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`: ຂໍ້ມູນສະຖິຕິ ແລະ ພາບ snapshot ຂອງເສັ້ນທາງ.
- `handle()`: ໄດ້ຮັບ `MpShardHandle`.

### `MpShardHandle`

ຫຼັກຈັບທີ່ມີຂອບເຂດລະຫວ່າງ coroutine ຂ້າມຄອບ ແລະ reactor, ຮອງຮັບ `send` / `recv` / `try_send` / `try_recv`, `open_stream`, `set_stream_class`, `switch_cc`, ການສົ່ງ-ຮັບຂໍ້ຄວາມແບບ datagram ແລະ `close`. ມັນຊ່ວຍຫຼີກລ່ຽງການນຳສະເໜີສະຖານະການເຊື່ອມຕໍ່ `Rc<RefCell<_>>` ອອກຈາກ thread ຂອງ reactor.

### `HioMpMux` ແລະ `MuxSessionHandle`

`HioMpMux` ໃຊ້ UDP port ຮ່ວມກັນ ແລະ TCP listener port ໜຶ່ງ ໂດຍອີງໃສ່ session ID ທີ່ຖືກປົກປິດ:

- `new(udp_li, tcp_listener_li)`: ເລີ່ມຕົ້ນ multiplexer ແບບ single-thread.
- `register(key, cfg)`: ລົງທະບຽນ session ດ້ວຍ `ObfsKey`, ແລ້ວສົ່ງຄືນ `MuxSessionHandle`.
- `attach_udp_link` / `attach_tcp_link`: ຍຶດຕິດ carrier ແບບ roaming ຫຼື fallback ເຂົ້າກັບ session ທີ່ມີຢູ່ແລ້ວ.
- `unregister`, `has_session`, `session_cnt`, `udp_addr_li`, `udp_port_li`, `tcp_port_li`: ການສອບຖາມໃນດ້ານການຈັດການ.
- `send_punch`: ສົ່ງຊຸດກວດກາเจาะทะลุ (punch) ທີ່ຖືກປົກປິດຈາກ UDP socket ຮ່ວມກັນ.
- `dial_mux_tcp`: ໂທໄປຫາ TCP listener port ຮ່ວມກັນຂອງຝ່າຍກົງຂ້າມ ແລະ ດຳເນີນການຢືນຢັນຕົວຕົນໃຫ້ສຳເລັດ.

`MuxSessionHandle` ແມ່ນຫຼັກຈັບຂອງ session ໜຶ່ງທີ່ລົງທະບຽນໄວ້ໃນ `HioMpMux`:

- `session_id()`: ເລກທີຂອງ session ທີ່ລົງທະບຽນ.
- `path_cnt()`: ຈຳນວນເສັ້ນທາງປັດຈຸບັນທີ່ລົງທະບຽນຜ່ານ multiplexer.
- ມາດຣິດທີ່ເຫຼືອສຳລັບ stream, datagram, handshake ແລະ ສະຖິຕິ ຈະນ

`mux_driver_cfg`, `mux_runtime_builder` ແລະ `tcp_rx_cap` ໃຫ້ການເກັບລະບົບແນະນຳຂອງຝັ່ງເຮືອນກິດ.

### ເຮືອນກິດການພັ່ນຖ້ຳ

`HioPunchHost` ລວມເຮັດ `PunchHost` ຂອງ [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), ໃຫ້ການຈັບ UDP, ຊຸດປອດ, ເປີດ TCP ສ່ວນໆ, ການພັກ ແລະ ເວລາ, ເຮັດໃຫ້ໂທລະຄວາມພັ່ນຖ້ຳສາມາດໃຊ້ງານໄດ້ເທົ່າ socket ສໍາເລັດຈິງ.

`ObfsPunchHost::new(key, dir_client)` ແຕກບົບລະດັບນຶ່ງຂອງ [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) ໃສ່ເພີ່ມ, ເຮັດໃຫ້ໂທລະຄວາມພັ່ນຖ້ຳທັງໝົດເຮັດວຽກຜ່ານເສັ້ນລາຍການສັນຍານລັບໄດ້ຢ່າງບໍ່ເຫັນ; `new_aead256` ໃຊ້ກີກ AES-256-GCM ທີ່ມີທິດທາງ.

### ຕາມທີ່ກ່ຽວຂ້ອງ

- [hio](https://atomgit.com/net3/hio): runtime ເອສິງກໍຣິກຖາມແບບສຳເລັດໄວ້ ແລະ socket ທາງດ້ານລຸ່ມ.
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core): ໂປຣຕໍກໍສະຖານະມາຊີນໂປຣຕໍກໍລະຫຼາມເພີ່ມ.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): ເສັ້ນຄວາມແຕກຕ່າງ ແລະ trait ສຳລັບ buffer.
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs): ການສັນຍານລັບ ແລະ ຄູ່ AEAD.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): ໂທລະຄວາມພັ່ນຖ້ຳ ແລະ ການຈັດການ.

## ລາຍລະອຽດການທົດສັງເຄາະປະສິດທິພາບ

${ ./bench/detail.md }
