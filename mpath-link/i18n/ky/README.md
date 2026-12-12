# Жүрүш убактысындагы датаграмма каналдары жок

Транспорттук катмар үчүн сокет ишке ашырылышынан ажыратылган канал модели аныкталат: `LinkAddr` / `LinkMeta` даректи, MTUду жана мүмкүнчүлүктөрдү сүрөттөйт, ал эми `AsyncLink` / `OwnedBuf` ээлигин кайтаруу ыкмасындагы асинхрондук жөнөтүү-кабыл алууну сүрөттөйт.

Көп жолдуу кыймылдаткыч каналды `LinkAddr` боюнча тандап, `LinkCaps` боюнча топтомдук иштетүүнү, GSOду, ECNду жана MTU издөөнү чечет; анын астында UDP, TCP, ретрансляция же эстелик ичиндеги ороо экенин билүүнүн кереги жок.

Сызык форматы [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) аркылуу ишке ашырылат; асинхрондук драйверди [hio](https://atomgit.com/net3/hio) менен туташтырууга болот.

## Колдонуу жана интерфейс

```rust
//! `LinkAddr` менен `LinkMeta` түзүүнү жана аларды эки тараптуу коддоо-чечүүнү көрсөтөт.

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // Коддоодон кийин ошол эле буферден чечүүдө дарек толугу менен калыбына келиши керек
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // Каналды байланыштырууда статикалык метадарек бир жолу толтурулат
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

### `LinkAddr` жана `LinkMeta`

`LinkAddr` ар кандай канал даректерин бирдиктүү түзүм менен билдирет: `kind`, `port_hint`, 16 байттык `ip` (IPv4 `::ffff:a.b.c.d` катары сакталат) жана `scope_id`; туруктуу узундуктагы коддоо `ADDR_WIRE_LEN` байтты түзөт.

`unspec(kind)` орун ээлеп турган даректи түзөт; `loopback_v4(port)` тестирлөө жана ороо боюнча эталондор үчүн `127.0.0.1` IPv4 ороо канал дарегин түзөт; `from_socket_addr` / `from_tcp_addr` `SocketAddr`ден дарек түзөт; `to_socket_addr` UDP/TCP даректери үчүн гана натыйжа кайтарат; `is_v4_mapped` IPv4 маппинг префиксинин бар-жогун аныктайт.

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip` даректин глобалдык багытталуучу экенин аныктайт; жеке тармактарды, CGNATти, Fake-IPни, ороо, каналдык жергиликтүү жана документтик даректерди четтетет; `mpath-pubip` жана `mpath-doh` ушул текшерүүнү кайра колдонушат.

`LinkMeta` — байланыштырылгандан кийин өзгөрбөгөн сүрөттөмө: каналдын `id` номери, `kind` түрү, `caps` мүмкүнчүлүктөрү, бир пакеттин максималдуу `mtu` өлчөмү, GSOнун максималдуу `gso_max_seg` сегменти жана `local` жергиликтүү дареги.

### Ыктыярлуу IP коддоо-чечүү

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)` 1 байттык үй-бүлө белгисин (`0` / `4` / `6`) жана 4/16 байттык дарек коддоосун колдонуп, IPv4/IPv6 учтарын ыктыярлуу коддойт; бул `bbb` жана `msync` системаларынын башкаруу бетиндеги билдирүүлөрүн кайра колдонуу үчүн керек.

### `LinkKind` жана `LinkCaps`

`LinkKind` `UdpV4` / `UdpV6` / `UdpDual`, `TcpV4` / `TcpV6` / `TcpDual`, `Relay`, `Overlay`, `InMemory` жана `Custom` түрлөрүн камтыйт; `is_udp` / `is_tcp` / `is_socket` тармактарды тандоо үчүн колдонулат.

`LinkCaps` — `u16` форматындагы мүмкүнчүлүк биттери:

- `BATCH_SEND` / `BATCH_RECV`: топтомдук жөнөтүү жана кабыл алуу.
- `GSO` / `GRO`: жөнөтүүдө сегменттөөнү жүктөмдөн алуу жана кабыл алууда агрегациялоо.
- `ECN`: ECN белгилерин окуу жана жазуу мүмкүнчүлүгү.
- `IPV6`: IPv6 каналы.
- `LOCAL_ONLY`: жергиликтүү түрдө гана колдонууга болот.
- `RELIABLE_STREAM`: ишенимдүү жана иреттүү агым ташуучусу; пакет деңгээлиндеги кайра жөнөтүүнү жана кысым көзөмөлүн өткөрүп жиберет.
- `MULTIPLEX_RELAY`: ретрансляциялык мультиплекстелген кадр форматы.
- `MAY_FRAGMENT`: фрагментсиз иштөөгө кепилдик жок; жогору багыттагы MTU издөөнү өткөрүп жиберет.

### `RxMeta`

Кабыл алуу аяктагандагы метадарек: `len` — жарактуу байттардын саны, `src` — каршы тараптын дареги, `gso_seg` — агрегацияланган сегменттердин саны, `ecn` — ECN биттери, `head` — ачык тексттин башталыш офсети жана `buf_idx` — уячанын индекси. `plain` жүктөмдү азайтуу маалыматы жок кадимки маанини түзөт.

### `AsyncLink` жана `OwnedBuf`

`OwnedBuf` — буферлер пулунун ээлигине байланыштуу абстракция: `as_slice` / `as_mut_slice`, `clear`, `copy_from`, `try_copy_from` (сыйымдуулук жетпесе `false` кайтарат), `truncate`, `capacity`, ошондой эле ыктыярлуу `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend` ыкмалары. `Vec<u8>` бул өзгөчөлүктү ишке ашырган.

`AsyncLink<B: OwnedBuf>` жүрүш убактысындагы ресурстарга байланышпайт жана кайтаруучу future `Send` чектөөсүнө ээ эмес:

- `meta`: `&LinkMeta` кайтарат.
- `send_to(dst, buf)` / `recv_from(buf)`: жөнөтүүдөн же кабыл алуудан кийин буферди кайтарып, `(натыйжа, buf)` кайтарат.
- `recv_meta_from(buf)`: `RxMeta` менен бирге кабыл алат; `recv_meta_bytes` түздөн-түз `BytesMut` ичине кабыл алат, колдоно албаган арка-тарап `Unsupported` кайтарат.
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`: тоскоолдуксуз тез жолдор; `None` `WouldBlock` же колдоо жок экенин билдирет.
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`: баш жагын камсыздап, буферди ошол жеринде каптоо жана даярдалган буферди жөнөтүү.
