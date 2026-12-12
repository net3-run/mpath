# Везе датаграма без времена извршавања

Дефинише модел везе за транспортни слој, одвојен од реализације сокета: `LinkAddr` / `LinkMeta` описују адресу, MTU и могућности, а `AsyncLink` / `OwnedBuf` описују асинхрони пријем и слање са враћањем власништва.

Вишепуташки механизам бира везу на основу `LinkAddr`, а на основу `LinkCaps` одлучује о пакетном обрађивању, GSO, ECN и тестирању MTU; није му потребно знати да ли је доњи слој UDP, TCP, ретранслатор или меморијска петља.

Линиски формат реализује [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec); асинхрони погон може да се повеже са [hio](https://atomgit.com/net3/hio).

## Употреба и интерфејси

```rust
//! Пример конструисања и обостраног кодирања/декодирања `LinkAddr` и `LinkMeta`.

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // Након кодирања, декодирање из истог бафера требало би потпуно да обнови адресу
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // Приликом везивања везе, статичке метаподатке се уносе једном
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

### `LinkAddr` и `LinkMeta`

`LinkAddr` користи униформни распоред за представљање различитих адреса веза: `kind`, `port_hint`, 16 бајтова `ip` (IPv4 се чува као `::ffff:a.b.c.d`) и `scope_id`; кодирање фиксне дужине заузима `ADDR_WIRE_LEN` бајтова.

`unspec(kind)` генерише резервну адресу; `loopback_v4(port)` конструише IPv4 петљасту адресу везе за `127.0.0.1`, за тестирање и петљасте реперне тестове; `from_socket_addr` / `from_tcp_addr` конструишу из `SocketAddr`; `to_socket_addr` враћа резултат само за UDP/TCP адресе; `is_v4_mapped` проверава IPv4 мапирани префикс.

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip` проверавају да ли је адреса глобално рутирајућа, изузимајући приватне сегменте, CGNAT, Fake-IP, петљу, локалне везе и документе адресе; `mpath-pubip` и `mpath-doh` поново користе ову проверу.

`LinkMeta` је опис који након везивања више не пролази измене: број везе `id`, тип `kind`, могућности `caps`, максимална величина једног пакета `mtu`, максималан број GSO сегмената `gso_max_seg` и локална адреса `local`.

### Опционално кодирање/декодирање IP

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)` користе 1-бајтову ознаку породице (`0` / `4` / `6`) + 4/16 бајтова адресе за кодирање опционалних IPv4/IPv6 крајњих тачака; намењено поновној употреби у контролним порукама `bbb` и `msync`.

### `LinkKind` и `LinkCaps`

`LinkKind` обухвата `UdpV4` / `UdpV6` / `UdpDual`, `TcpV4` / `TcpV6` / `TcpDual`, `Relay`, `Overlay`, `InMemory` и `Custom`; `is_udp` / `is_tcp` / `is_socket` служе за гранање.

`LinkCaps` су `u16` битови могућности:

- `BATCH_SEND` / `BATCH_RECV`: пакетно слање и пријем.
- `GSO` / `GRO`: дељење сегмената при слању и обједињавање при пријему.
- `ECN`: могућност читања и записивања ECN ознака.
- `IPV6`: IPv6 веза.
- `LOCAL_ONLY`: доступна само на локалном рачунару.
- `RELIABLE_STREAM`: поуздан и уредан ток података; прескаче поновно слање на нивоу пакета и контролу загушења.
- `MULTIPLEX_RELAY`: формат оквира за ретранслатор са мултиплексирањем.
- `MAY_FRAGMENT`: не може се гарантовати да неће бити фрагментације; прескаче тестирање MTU-а ка вишим вредностима.

### `RxMeta`

Метаподаци о завршетку пријема: `len` — број важећих бајтова, `src` — адреса супротног краја, `gso_seg` — број обједињених сегмената, `ecn` — ECN битови, `head` — почетни помак нешифрованог податка и `buf_idx` — индекс слота. `plain` конструише подразумевану вредност без информација о дељењу сегмената.

### `AsyncLink` и `OwnedBuf`

`OwnedBuf` је апстракција власништва над пулним бафером: `as_slice` / `as_mut_slice`, `clear`, `copy_from`, `try_copy_from` (враћа `false` ако нема довољно капацитета), `truncate`, `capacity`, као и опционални `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend`. `Vec<u8>` већ реализује овај интерфејс.

`AsyncLink<B: OwnedBuf>` не везује време извршавања; враћени future нема ограничење `Send`:

- `meta`: враћа `&LinkMeta`.
- `send_to(dst, buf)` / `recv_from(buf)`: након слања или пријема враћају бафер, резултат је `(резултат, buf)`.
- `recv_meta_from(buf)`: враћа `RxMeta` уз податак; `recv_meta_bytes` директно прима у `BytesMut`, а неподржана позадина враћа `Unsupported`.
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`: брзе неблокирајуће путање; `None` означава `WouldBlock` или неподржаност.
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`: резервација почетног простора, инкапсулација на месту и слање већ припремљеног бафера.
