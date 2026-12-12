# Датаграмска врска без податоци во врме на извршување

За транспортниот слој се дефинира модел на врски одвоен од реализацијата на сокети: `LinkAddr` / `LinkMeta` ги опишуваат адресата, MTU и можностите, а `AsyncLink` / `OwnedBuf` го опишуваат асинхроното испраќање и примање со враќање на сопственоста.

Мултипатскиот механизам избира врски според `LinkAddr`, а според `LinkCaps` одлучува за групна обработка, GSO, ECN и откривање на MTU, без да треба да знае дали основниот слој е UDP, TCP, ретранслација или мемориски повратен циклус.

Форматот на линијата е имплементиран преку [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec); асинхроните драјвери може да се поврзат со [hio](https://atomgit.com/net3/hio).

## Употреба и интерфејси

```rust
//! Демонстрација на конструирање и двонасочно кодирање/декодирање на `LinkAddr` и `LinkMeta`.

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // По кодирањето, при декодирање од истиот бафер, адресата треба целосно да се врати
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // При врзување на врската, статичките метадани се внесуваат еднократно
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

`LinkAddr` користи единствен распоред за претставување на различни адреси на врски: `kind`, `port_hint`, 16 бајти `ip` (IPv4 се чува како `::ffff:a.b.c.d`) и `scope_id`; фиксно-должинското кодирање зафаќа `ADDR_WIRE_LEN` бајти.

`unspec(kind)` создава местодржачка адреса; `loopback_v4(port)` конструира IPv4 повратен-циклус адреса `127.0.0.1`, за тестирање и реперни мерења; `from_socket_addr` / `from_tcp_addr` конструираат од `SocketAddr`; `to_socket_addr` враќа резултат само за UDP/TCP адреси; `is_v4_mapped` утврдува IPv4-мапиран префикс.

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip` утврдуваат дали адресата е глобално рутебилна, исклучувајќи приватни мрежни сегменти, CGNAT, Fake-IP, повратен циклус, локални на врската и документирани адреси; `mpath-pubip` и `mpath-doh` ја користат истата проверка.

`LinkMeta` е опис што не се менува по врзувањето: бројот на врската `id`, типот `kind`, можностите `caps`, максималната големина на еден пакет `mtu`, максималниот број GSO сегменти `gso_max_seg` и локалната адреса `local`.

### Опционално кодирање и декодирање на IP

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)` користат 1-бајтна ознака за семејството (`0` / `4` / `6`) + 4/16-бајтна адреса за кодирање на опционални IPv4/IPv6 крајни точки, за реупотреба во контролните пораки на `bbb` и `msync`.

### `LinkKind` и `LinkCaps`

`LinkKind` ги опфаќа `UdpV4` / `UdpV6` / `UdpDual`, `TcpV4` / `TcpV6` / `TcpDual`, `Relay`, `Overlay`, `InMemory` и `Custom`; `is_udp` / `is_tcp` / `is_socket` се користат за разгранување.

`LinkCaps` е `u16` збор со битуви за можности:

- `BATCH_SEND` / `BATCH_RECV`: групно испраќање и примање.
- `GSO` / `GRO`: исклучување на сегментацијата при испраќање и обединување при примање.
- `ECN`: ECN-ознаките можат да се читаат и запишуваат.
- `IPV6`: IPv6-врска.
- `LOCAL_ONLY`: достапна само на локалната машина.
- `RELIABLE_STREAM`: сигурен и уреден проток, со прескокнување на повторното испраќање на ниво на пакет и контролата на конгестија.
- `MULTIPLEX_RELAY`: формат на мултиплексирани рамки за ретранслација.
- `MAY_FRAGMENT`: не може да се гарантира отсуство на фрагментација; се прескокнува откривањето на MTU нагоре.

### `RxMeta`

Метаподатоци по завршувањето на примањето: `len` — број на важечки бајти, `src` — адреса на спротивниот крај, `gso_seg` — број на обединети сегменти, `ecn` — ECN-битови, `head` — почетен помест на нешифрираниот податок и `buf_idx` — индекс на слотот. `plain` создава стандардна вредност без информации за исклучување.

### `AsyncLink` и `OwnedBuf`

`OwnedBuf` е апстракција на сопственоста над пул од бафери: `as_slice` / `as_mut_slice`, `clear`, `copy_from`, `try_copy_from` (враќа `false` ако нема доволно простор), `truncate`, `capacity`, како и опционалните `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend`. `Vec<u8>` ја имплементира оваа карактеристика.

`AsyncLink<B: OwnedBuf>` не се врзува за врме на извршување; враќаните future-и немаат ограничување `Send`:

- `meta`: враќа `&LinkMeta`.
- `send_to(dst, buf)` / `recv_from(buf)`: по испраќањето или примањето го враќа баферот и враќа `(резултат, buf)`.
- `recv_meta_from(buf)`: ги прима и `RxMeta`; `recv_meta_bytes` директно ги прима во `BytesMut`, а неподдржани бекендови враќаат `Unsupported`.
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`: непречени брзи патеки; `None` означува `WouldBlock` или не е поддржано.
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`: резервирање простор на почетокот, инкапсулирање на самото место и испраќање на веќе подготвен бафер.
