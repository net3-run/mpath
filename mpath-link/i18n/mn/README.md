# Ажиллах орчин шаардлагагүй датаграм холбоос

Тээврийн түвшинд сокетийн хэрэгжүүлэлтээс салангид холбоосын загварыг тодорхойлно: `LinkAddr` / `LinkMeta` нь хаяг, MTU болон боломжийг тодорхойлж, `AsyncLink` / `OwnedBuf` нь эзэмшлийг буцаах хэлбэрийн асинхрон илгээх-авах үйлдлийг тодорхойлно.

Олон замын хөдөлгүүр нь `LinkAddr`-аар холбоосыг сонгож, `LinkCaps`-аар багцлах, GSO, ECN болон MTU илрүүлэлтийг шийдэх бөгөөд доод түвшин нь UDP, TCP, ретранслятор эсвэл санах ойн эргэлт эсэхийг мэдэх шаардлагагүй.

Шугамын форматыг [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) хэрэгжүүлнэ; асинхрон драйверыг [hio](https://atomgit.com/net3/hio)-той холбож болно.

## Хэрэглээ ба интерфейс

```rust
//! `LinkAddr` болон `LinkMeta`-г бүтээж, хоёр тал руу кодчилж декодлохыг үзүүлнэ.

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // Кодчилсны дараа ижил буферээс декодлоход хаяг бүрэн сэргэгдэх ёстой
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // Холбоосыг холбох үед статик метамэдээллийг нэг удаа бөглөнө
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

### `LinkAddr` ба `LinkMeta`

`LinkAddr` нь төрөл бүрийн холбоосын хаягийг нэгдсэн зохион байгуулалтаар илэрхийлнэ: `kind`, `port_hint`, 16 байт `ip` (IPv4-ийг `::ffff:a.b.c.d` хэлбэрээр хадгална) болон `scope_id`; тогтмол урттай кодчлол нь `ADDR_WIRE_LEN` байт байна.

`unspec(kind)` нь орлуулах хаяг үүсгэнэ; `loopback_v4(port)` нь `127.0.0.1`-ийн IPv4 эргэлтийн холбоосын хаягийг бүтээж, тест болон эргэлтийн жишигт ашиглана; `from_socket_addr` / `from_tcp_addr` нь `SocketAddr`-аас бүтээнэ; `to_socket_addr` зөвхөн UDP/TCP хаягт үр дүн буцаана; `is_v4_mapped` нь IPv4-ийн зураглалын префиксийг шалгана.

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip` нь хаяг дэлхий даяар чиглүүлэгдэх эсэхийг шалгаж, хувийн сүлжээний хүрээ, CGNAT, Fake-IP, эргэлт, холбоосын локал болон баримт бичгийн хаягыг хасна; `mpath-pubip` болон `mpath-doh` энэ шалгалтыг дахин ашиглана.

`LinkMeta` нь холбогдсоны дараа өөрчлөгдөхгүй тодорхойлолт юм: холбоосын дугаар `id`, төрөл `kind`, боломж `caps`, нэг багцын дээд хэмжээ `mtu`, GSO-ийн хамгийн их сегментийн тоо `gso_max_seg` болон локал хаяг `local`.

### Сонголтот IP кодчлол

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)` нь 1 байт бүлгийн тэмдэг (`0` / `4` / `6`) + 4/16 байт хаягийн кодчлолоор сонголтот IPv4/IPv6 төгсгөлийг кодчилж, `bbb` болон `msync`-ийн удирдлагын хавтгайн мессежид дахин ашиглана.

### `LinkKind` ба `LinkCaps`

`LinkKind` нь `UdpV4` / `UdpV6` / `UdpDual`, `TcpV4` / `TcpV6` / `TcpDual`, `Relay`, `Overlay`, `InMemory` болон `Custom`-ийг хамарна; `is_udp` / `is_tcp` / `is_socket` нь салбарлахад ашиглагдана.

`LinkCaps` нь `u16` боломжийн битүүд:

- `BATCH_SEND` / `BATCH_RECV`: багцлан илгээх-авах.
- `GSO` / `GRO`: илгээх сегментчилэлтийн ачааллыг бууруулах ба авахыг нэгтгэх.
- `ECN`: ECN тэмдэглэгээг уншиж, бичих боломжтой.
- `IPV6`: IPv6 холбоос.
- `LOCAL_ONLY`: зөвхөн локал машин дээр ашиглах боломжтой.
- `RELIABLE_STREAM`: найдвартай, дараалалтай урсгалын зөөвөрлөгч бөгөөд багц түвшний дахин илгээлт болон түгжрэлийн хяналтыг алгасна.
- `MULTIPLEX_RELAY`: ретрансляторын олон сувгийн фрейм формат.
- `MAY_FRAGMENT`: фрагментгүй байхыг баталгаажуулж чадахгүй тул дээш MTU илрүүлэлтийг алгасна.

### `RxMeta`

Хүлээн авалт дууссаны метамэдээлэл: `len` — хүчинтэй байтны тоо, `src` — эсрэг талын хаяг, `gso_seg` — нэгтгэсэн сегментийн тоо, `ecn` — ECN бит, `head` — тодорхой өгөгдлийн эхлэх шилжилт, `buf_idx` — слотын индекс. `plain` нь ачаалал бууруулах мэдээлэлгүй анхдагч утгыг бүтээнэ.

### `AsyncLink` ба `OwnedBuf`

`OwnedBuf` нь pool-жсон буферын эзэмшлийн абстракц юм: `as_slice` / `as_mut_slice`, `clear`, `copy_from`, `try_copy_from` (багтаамж хүрэлцэхгүй бол `false` буцаана), `truncate`, `capacity`, мөн сонголтот `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend`. `Vec<u8>` нь энэ шинжийг аль хэдийн хэрэгжүүлсэн.

`AsyncLink<B: OwnedBuf>` нь ажиллах орчинд холбогдохгүй бөгөөд буцаах future нь `Send` хязгаарлалтгүй:

- `meta`: `&LinkMeta` буцаана.
- `send_to(dst, buf)` / `recv_from(buf)`: илгээж, хүлээн авсны дараа буферыг буцааж, `(үр дүн, buf)` буцаана.
- `recv_meta_from(buf)`: `RxMeta`-г хавсаргана; `recv_meta_bytes` нь шууд `BytesMut` руу хүлээн авч, дэмждэггүй backend нь `Unsupported` буцаана.
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`: блоклохгүй хурдан зам бөгөөд `None` нь `WouldBlock` эсвэл дэмждэггүйг илэрхийлнэ.
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`: толгойн зайг урьдчилан нөөцлөх, байрлал дээр нь бүрхэх болон бэлтгэсэн буферыг илгээх.
