# Канал датаграм без часу выканання

Для транспартнага ўзроўню вызначаецца мадэль канала, аддзеленая ад рэалізацыі сокетаў: `LinkAddr` / `LinkMeta` апісваюць адрас, MTU і магчымасці, а `AsyncLink` / `OwnedBuf` — асінхранныя прыём і перадачу з вяртаннем уласнасці.

Шматкаляевы рухавік выбірае канал паводле `LinkAddr` і вызначае пакетную апрацоўку, GSO, ECN і даследаванне MTU паводле `LinkCaps`; яму не трэба ведаць, ці з'яўляецца нізавая тэхналогія UDP, TCP, рэле або памятнае зваротнае кольца.

Фармат запісу ў лініі рэалізаваны ў [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec); асінхранны кіраўнік можна падключыць да [hio](https://atomgit.com/net3/hio).

## Выкарыстанне і інтэрфейсы

```rust
//! Дэманстрацыя стварэння і двухбаковага кадавання/дэкадавання `LinkAddr` і `LinkMeta`.

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // Пасля кадавання дэкадаванне з таго ж буфера павінна цалкам аднавіць адрас
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // Пры прывязцы канала адначасова задаюцца статычныя метададзеныя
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

### `LinkAddr` і `LinkMeta`

`LinkAddr` выкарыстоўвае адзіную структуру для прадстаўлення розных адрасаў каналаў: `kind`, `port_hint`, 16 байт `ip` (IPv4 захоўваецца як `::ffff:a.b.c.d`) і `scope_id`; фіксаваны код займае `ADDR_WIRE_LEN` байт.

`unspec(kind)` стварае загалоўны адрас; `loopback_v4(port)` стварае IPv4-адрас зваротнага канала `127.0.0.1` для тэставання і зваротнаканальных эталонаў; `from_socket_addr` / `from_tcp_addr` ствараюць адрас з `SocketAddr`; `to_socket_addr` вяртае вынік толькі для адрасаў UDP/TCP; `is_v4_mapped` вызначае наяўнасць перадфікса IPv4-адлюстравання.

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip` вызначаюць, ці з'яўляецца адрас глабальна маршрутызавальным, выключаючы прыватныя сеткавыя сегменты, CGNAT, Fake-IP, зваротны канал, адрасы каналавага лакальнага ўзроўню і дакументацыйныя адрасы; `mpath-pubip` і `mpath-doh` паўторна выкарыстоўваюць гэтую сістэму праверкі.

`LinkMeta` — гэта апісанне, якое пасля прывязкі больш не змяняецца: нумар канала `id`, тып `kind`, магчымасці `caps`, максімальны памер пакета `mtu`, максімальная колькасць сегментаў GSO `gso_max_seg` і лакальны адрас `local`.

### Альтэрнатыўнае кадаванне IP

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)` выкарыстоўваюць 1-байтавы маркер сямейства (`0` / `4` / `6`) і 4/16 байт адраса для альтэрнатыўнага кадавання канцавых пунктаў IPv4/IPv6; гэты механізм паўторна выкарыстоўваецца кіруначнымі паведамленнямі `bbb` і `msync`.

### `LinkKind` і `LinkCaps`

`LinkKind` ахоплівае `UdpV4` / `UdpV6` / `UdpDual`, `TcpV4` / `TcpV6` / `TcpDual`, `Relay`, `Overlay`, `InMemory` і `Custom`; `is_udp` / `is_tcp` / `is_socket` выкарыстоўваюцца для разгалінавання.

`LinkCaps` — гэта 16-бітавае поле магчымасцей:

- `BATCH_SEND` / `BATCH_RECV`: пакетная перадача і прыём.
- `GSO` / `GRO`: разгрузка сегментацыі пры перадачы і аб'яднанне пры прыёме.
- `ECN`: магчымасць чытання і запісу маркераў ECN.
- `IPV6`: канал IPv6.
- `LOCAL_ONLY`: даступны толькі на лакальнай машыне.
- `RELIABLE_STREAM`: надзейны ўпарадкаваны струменевы носьбіт, які апускае пакакетныя паўторы і кіраванне загрузкам.
- `MULTIPLEX_RELAY`: фармат рэлейных кадраў з шматразовым выкарыстаннем.
- `MAY_FRAGMENT`: немагчымасць гарантаваць адсутнасць фрагментацыі; даследаванне вышэйшага MTU апускаецца.

### `RxMeta`

Метададзеныя аб завяршэнні прыёму: `len` — колькасць карысных байт, `src` — адрас адпраўніка, `gso_seg` — колькасць аб'яднаных сегментаў GSO, `ecn` — біты ECN, `head` — зрух пачатку адкрытага тэксту і `buf_idx` — індэкс слота. `plain` стварае значэнне па змаўчанні без інфармацыі пра разгрузку.

### `AsyncLink` і `OwnedBuf`

`OwnedBuf` — гэта абстракцыя ўласнасці для пулавых буфераў: `as_slice` / `as_mut_slice`, `clear`, `copy_from`, `try_copy_from` (вяртае `false` пры недастатковай ёмістасці), `truncate`, `capacity`, а таксама альтэрнатыўныя `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend`. `Vec<u8>` ужо рэалізуе гэты інтэрфейс.

`AsyncLink<B: OwnedBuf>` не прывязваецца да часу выканання, а вярнуты future не мае абмежавання `Send`:

- `meta`: вяртае `&LinkMeta`.
- `send_to(dst, buf)` / `recv_from(buf)`: пасля перадачы або прыёму буфер вяртаецца; вынік — `(вынік, buf)`.
- `recv_meta_from(buf)`: прыём з дадатковым `RxMeta`; `recv_meta_bytes` прымае даныя непасрэдна ў `BytesMut`; для непідтрымліваных бэкендаў вяртаецца `Unsupported`.
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`: неблокуючыя хуткія шляхі; `None` азначае `WouldBlock` або непадтрымку.
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`: зарэзерваванне прасторы ў пачатку, упакоўка на месцы і перадача ўжо падрыхтаванага буфера.
