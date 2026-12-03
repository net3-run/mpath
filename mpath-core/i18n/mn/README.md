# Олон замаар найдвартай дамжуулалын протокол

`MpSession` нь I/Г-гүй олон замаар найдвартай дамжууллын төлөвийн автом болно. Дуудагч хүлээсэн датаграм болон `Instant`-ийг оруулж, илгээх датаграмыг гаргана. Гэрээлэл, зам бүрт салсан пакетын дугаарын орон зай, зам хооронд сонголтоор дахин илгээх, урсгалын зохион байгуулалт болон хавцлын удирдлага нь төлөвийн автом дотор гүйцэтгэгдэнэ.

Нэг сессийг урсгаалаар `Control` / `Highspeed` / `Smooth` илгээлтийн сувагийг сонгож болно. Зам бүр хурдтай болон зэрэгцсэн хоёр хавцлын удирдлагын сувагийг хадгална. Замыг нэмэх, татах, дараа нь шинэчлэх, дахин холбох боломжтой бөгөөд олон сүргийн карт, дээжлэх, саад үүсгэлийг шат арилгахад ашиглагдана.

Үндсэн хэсэг нь async runtime-ээс хамаарахгүй. Салбарын формат нь [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec)-ийг ашигладаг, хавцлын алгоритм нь [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc)-ийг ашигладаг, async удирдлагыг [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) болон [hio](https://atomgit.com/net3/hio) дээр харна.

## Цуваа

${ ./bench/overview.md }

## Хэрэглэх болон интерфэс

```rust
//! Дүрслэл: дотоодын дугуйлан бүсэнд runtime-гүй `MpSession` хоёр талыг байгуулж, өгөгдөл солилцохыг харуулна.

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // Илгээх датаграмыг гаргаж, пакет бүрийг эсрэг талд өгнө
  let mut q = VecDeque::new();
  src.poll_transmit(now, &mut |_, buf| {
    q.push_back(buf.to_vec());
    buf.len()
  });
  while let Some(pkt) = q.pop_front() {
    if dst.path_cnt() == 0 && (dst.role() == Role::Server || dst.is_known_peer(src_addr)) {
      let _ = dst.add_path_with_caps(0, src_addr, LinkCaps::NONE, now);
    }
    let _ = dst.on_datagram(0, &pkt, now);
  }
}

fn main() -> aok::Result<()> {
  let mut now = Instant::now();
  let cli_addr = LinkAddr::loopback_v4(40001);
  let srv_addr = LinkAddr::loopback_v4(40002);

  // Сервер дотоодын портыг урьдчилан тохируулж, клиент нь серверийн замыг нэмнэ
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Хуваасан гэрээлэл, хоёр тал Active болох хүртэл
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // Хурдтай эрэмбэсэн урсгалыг нээж, бичиж дуусгана
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // Эсрэг талын дахин нийлүүлэлтийг удирдаж, бүтэн хэсгийг гаргана
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if let Some(chunk) = server.poll_chunk() {
      assert_eq!(chunk.data.as_ref(), b"hello mp");
      break;
    }
    now += Duration::from_millis(2);
  }

  client.close(CloseReason::Normal, now);
  pump(&mut client, &mut server, cli_addr, now);
  Ok(())
}
```

### `MpSession`

`new(role, cfg, local_port_li, now)` нь сессийг үүсгэнэ; `state`, `role`, `conv`, `is_active`, `is_closed`, `peer_caps`, `peer_mtu` нь холбоосын төлөвийг асууна.

Өгөгдөлийн оролтын цэг нь `on_datagram(path_id, &[u8], now)` болон нууцлалтгүй `on_datagram_bytes(path_id, Bytes, now)` бөгөөд буцааж авсан байтын тоог харуулна. Өгөгдөлийн гаралтын цэг нь `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)` эсвэл `TxSink`-ийн `poll_transmit_into`-оор дуудагчийн дэлгэцийн цогц бүс рүү шууд бичнэ. `next_timer(now)` нь дараагийн удирдах цаг мөчийг буцаана.

Урсгалын интерфэс: `open_stream(class, ordered)` урсгалыг үүсгэнэ, `queue_send` / `queue_send_or_return` бичнэ, `finish_stream` илгээлтийг дуусгана, `poll_chunk` `Chunk { stream, data, fin }`-ийг гаргана, `set_stream_class` идэвхтэй урсгалын сувгийг дараа нь солих боломж өгнө.

Сессийн түвшний найдваргүй датаграм нь `max_datagram_payload`, `queue_datagram`, `poll_datagram`-ээр хянагдана.

### Замын удирдлага

`add_path` / `add_path_with_caps` / `add_path_with_meta` замаар нэмж зам дугаарыг буцаана. `add_path_with_meta` нь адресийн гэр бүлээр анхны MTU болон судалгааны хязгаарыг сонгоно: IPv4 нь 1340 байт өгч, дээд хязгаар 1472, IPv6 нь 1200 байт өгч, дээд хязгаар 1452, их цомогны хязгаар нь 8972 хүртэл. `MAY_FRAGMENT`-тай бол дээш судлахыг алгана; хуваахад дэмжигдэж байвал `on_path_emsgsize` нь RTT-гүй дээд хязгаарыг шаажилна, дараа нь талбай болон агын алхамаар дээш судлах. Бага пакет хэвийн ажиллаж, том пакет дарааллаар алдагдах үед хазайлал гэж тодорхойлж, 1200-д буцааж, 3, 8, 15, 30 секундын зааварчлалтайгаар дахин судлах.

- `add_path_at` шинэ холбоогоор татсан зайг дараа нь авч, шугамын пакет дугаарын төлөвийг хадгална.
- `retire_path` / `retire_stale_path` тодорхой эсвэл удаан хугацаагаар хариулаагүй замыг татна, `free_path_slot_cnt` нь чөлөөт зайг асууна.
- `rebind_path` нь адрес өөрчлөгдсөн дараа эсрэг талыг дахин холболно, `find_rebind_path` нь дахин холбох боломжтой замыг хайна.
- `on_path_lost` нь замыг алдсан гэж тэмдэглэнэ, `drain_path` нь дундаас дамжих пакетыг зайлсан дараа хаана.
- `register_peer_addr` / `is_known_peer` нь зөвшөөрөгдөх эсрэг талын адресийг хадгална, `observed_addr` / `announce_observed_addr` нь NAT ажигласан адресийг боловсруулна.

### Урсгал, хавцал болон датаграм

`StreamClass` нь `Control` (дохиолол болон каталог), `Highspeed` (үндсэн дэлгэцийн жижиглэлт), `Smooth` (хэвтүү болон бага суллагаа) гэж хуваагдана; зохион байгуулалтын эрэмбэ нь `Control > Highspeed > Smooth` бөгөөд `Smooth` нь хэт дараа хийхээс сэргийлэх доод хязгаарыг хадгална. `set_congestion_mode(mode, now)` нь найдваргүй бүх замаар `mpath-cc` горимыг солино.

`PathState` нь `Probe`, `Active`, `Standby`, `Draining`, `Closed` байх бөгөөд `is_live` нь урсгал даах боломжтой эсэхийг тодорхойлно. `CloseReason` нь хэвийн хаах, хугацаа хэтэрсэн, ашиглаж буй, протоколын алдаа, татгалзсан, хувилбар зөв биш, сессийн зөв биш гэх мэтгээг ялгахыг хэрэглэнэ.

### Ажиглалт

`stats()` нь `SessionStats`-ийг буцааж, төлөв, сессийн дугаар, замын тоо, идэвхтэй замын тоо, цонх болон дундаас дамжих байт, илгээлтийн хурд болон pacing хурд, хамгийн бага `srtt`, хамгийн их дараалалтын суллагаа, хамгийн муу алдагдлын хэм, дахин илгээсэн пакетын тоо, хүлээлтийн дэлгэц болон илгээлтийн дараалал багтана.

`path_stat_into(&mut Vec<PathStat>)` нь зам бүрээр дүрс тогтоосныг хийнэ, талбаруудад `link_idx`, `slot`, `state`, `reliable`, `ipv6`, `remote`, `srtt_us`, `loss_ppm`, `cwnd`, `inflight`, `delivered`, `rx_byte`, `mtu` багтана. `path_bind`, `path_mtu`, `path_srtt`, `path_delivered`, `path_rx_byte` нь тус бүрээр асуулахыг олгоно.

### Салбарын формат болон FEC

`wire` модуль нь 11 байтын пакет толгой, нийлүүлэгдэх цомог, `AckFrame` / `SackRange`, `Hello` / `HelloAck`, `CloseReason` болон `PacketKind` зэрэг төрлүүдийг гаргана, сессигээс үл хамааруулан пакет бүрдэх эсвэл шалгах боломжтой.

`fec` модуль нь `FecEncoder`, `FecDecoder` болон `FecParityFrame`-ийг гаргана, сессийн гадна бүлгээрэнгүүр урьдчилан засварлалтыг хэрэглэнэ; `MpConfig`-ийн `fec_group_len` болон `fec_parity_cnt` нь сессийн дотоодын дутал харьцааг удирдана.

### Тохиргоо

| Талбар                             | Өгнөх утга     | Алсын утга                                    |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472    | Анхны болон дээд MTU                          |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB | Сессийн цонх                                  |
| `path_max`                         | 32             | Замын дээд хязгаар                            |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16      | Суллагаатай болон баталгааны хурдыг бууруулах |
| `keepalive` / `idle_timeout`       | 15 s / 60 s    | Өдөржлэг болон суллах хугацаа                 |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0          | FEC бүлэг болон шалгах пакетын тоо            |
| `cc`                               | Өгнөх          | Замын хавцлын удирдлагын тохиргоо             |

## Цувааны хэмжилтийн дэлгэрэнгүй

${ ./bench/detail.md }
