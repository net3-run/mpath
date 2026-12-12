# Эш вакыты датаграмнары булмаган каналлар

Тапшыру катламы өчен сокет гамәлгә ашыруыннан аерылган канал моделен билгели: `LinkAddr` / `LinkMeta` адресны, MTU-ны һәм мөмкинлекләрне тасвирлый, ә `AsyncLink` / `OwnedBuf` милекне кире кайтару принцибына нигезләнгән асинхрон җибәрү-кабул итүне тасвирлый.

Күп юнәлешле двигатель `LinkAddr` буенча каналны сайлый, ә `LinkCaps` буенча пакетлап эшкәртүне, GSO-ны, ECN-ны һәм MTU эзләвен билгели; аңа аскы катламның UDP, TCP, ретрансляция яки хәтер эчендәге эйләнмә канал булуын белү кирәкми.

Сызык форматы [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) ярдәмендә гамәлгә ашырылган; асинхрон драйверны [hio](https://atomgit.com/net3/hio) белән тоташтырырга мөмкин.

## Куллану һәм интерфейслар

```rust
//! `LinkAddr` һәм `LinkMeta` объектларын төзүне, шулай ук аларны кодлау-кодтан чыгаруны күрсәтү.

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // Кодлаганнан соң шул ук буфердан кодтан чыгарганда, адрес тулысынча торгызылырга тиеш.
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // Каналны бәйләгәндә статик метамәгълүматны бер тапкыр тултыру.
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

### `LinkAddr` һәм `LinkMeta`

`LinkAddr` төрле канал адресларын бердәй структура белән күрсәтә: `kind`, `port_hint`, 16 байтлы `ip` (IPv4 өчен `::ffff:a.b.c.d` рәвешендә саклана) һәм `scope_id`; даими озынлыктагы кодлау күләме — `ADDR_WIRE_LEN` байт.

`unspec(kind)` урын тотучы адрес тудыра; `loopback_v4(port)` тестлар һәм эйләнмә канал эталоннары өчен `127.0.0.1` IPv4 эйләнмә канал адресын төзи; `from_socket_addr` / `from_tcp_addr` `SocketAddr` нигезендә адрес төзи; `to_socket_addr` UDP/TCP адреслары өчен генә нәтиҗә кайтара; `is_v4_mapped` IPv4-карталаштыру префиксы булу-булмавын билгели.

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip` адресның глобаль юнәлешле булу-булмавын билгели, ягъни шәхси челтәр өлкәләрен, CGNAT-ны, Fake-IP-ны, эйләнмә, канал-җирле һәм документация адресларын искәртми; `mpath-pubip` һәм `mpath-doh` шушы тикшерү системасын кабат куллана.

`LinkMeta` — бәйләнгәннән соң үзгәрми торган тасвирлама: канал идентификаторы `id`, төре `kind`, мөмкинлекләре `caps`, бер пакет өчен максималь зурлык `mtu`, GSO-ның максималь сегментлар саны `gso_max_seg` һәм җирле адрес `local`.

### Ихтыяри IP кодлау-кодтан чыгару

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)` 1 байтлык гаилә билгесе (`0` / `4` / `6`) + 4/16 байтлы адрес белән IPv4/IPv6 очларын ихтыяри рәвештә кодлый; бу `bbb` һәм `msync` системаларының идарә өлкәсе хәбәрләрендә кабат кулланыла.

### `LinkKind` һәм `LinkCaps`

`LinkKind` түбәндәгеләрне колачлый: `UdpV4` / `UdpV6` / `UdpDual`, `TcpV4` / `TcpV6` / `TcpDual`, `Relay`, `Overlay`, `InMemory` һәм `Custom`; тармакларны сайлау өчен `is_udp` / `is_tcp` / `is_socket` кулланыла.

`LinkCaps` — `u16` форматындагы мөмкинлек битләре:

- `BATCH_SEND` / `BATCH_RECV`: пакетлап җибәрү-кабул итү.
- `GSO` / `GRO`: җибәрүдә сегментлауны йөкләүсез башкару һәм кабул итүдә агрегация.
- `ECN`: ECN билгеләрен уку-язу мөмкин.
- `IPV6`: IPv6 каналы.
- `LOCAL_ONLY`: барышы үз машинасында гына кулланыла.
- `RELIABLE_STREAM`: ышанычлы һәм тәртипле агым ташыгычы; пакет дәрәҗәсендә кабат җибәрүне һәм тыгылма белән идарә итүне читләтеп үтә.
- `MULTIPLEX_RELAY`: ретрансляциядә кадрларны мультиплекслау форматы.
- `MAY_FRAGMENT`: фрагментациясез эшләү гарантияләнми, шуңа күрә югарырак MTU эзләүне читләтеп үтә.

### `RxMeta`

Кабул итү тәмамланганда бирелә торган метамәгълүмат: `len` — файдалы байтлар саны, `src` — каршы як адресы, `gso_seg` — агрегацияләнгән сегментлар саны, `ecn` — ECN битләре, `head` — шифрланмаган мәгълүматның башлангыч тайпылышы һәм `buf_idx` — урын индексы. `plain` йөкләүсез мәгълүматсыз стандарт кыйммәтне тудыра.

### `AsyncLink` һәм `OwnedBuf`

`OwnedBuf` — буферлар пулыннан файдаланучы милек абстракциясе: `as_slice` / `as_mut_slice`, `clear`, `copy_from`, `try_copy_from` (сыйдырышлык җитмәсә `false` кайтара), `truncate`, `capacity`, шулай ук ихтыяри `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend`. `Vec<u8>` бу үзлекне инде гамәлгә ашырган.

`AsyncLink<B: OwnedBuf>` эш вакытына бәйләнми, шуңа күрә кайтарылган future-ларда `Send` чикләве юк:

- `meta`: `&LinkMeta` кайтара.
- `send_to(dst, buf)` / `recv_from(buf)`: җибәргәннән/кабул иткәннән соң буферны кире кайтара, нәтиҗәдә `(нәтиҗә, buf)` кайтара.
- `recv_meta_from(buf)`: `RxMeta` белән бергә кабул итә; `recv_meta_bytes` мәгълүматны турыдан-туры `BytesMut` эченә кабул итә, хупламаган арткы катлам `Unsupported` кайтара.
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`: тоткарланмый торган тиз юллар; `None` — `WouldBlock` яки хупланмауны белдерә.
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`: баш өлешенә урын калдыру, буферны урынында ябыклау һәм әзер буферны җибәрү.
