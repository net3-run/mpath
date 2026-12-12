# Връзка за пакети без runtime

Дефинира се модел на връзката, който отцепва транспортния слой от реализацията на сокета: `LinkAddr` / `LinkMeta` описват адреса, MTU и възможностите, а `AsyncLink` / `OwnedBuf` описват асинхронно приемане и изпращане с връщане на собствеността.

Многопътният механизъм избира връзката според `LinkAddr` и определя пакетната обработка, GSO, ECN и откриване на MTU според `LinkCaps`, без да е необходимо да знае дали основната технология е UDP, TCP, ретрансляция или цикъл в паметта.

Форматът на линията е реализиран чрез [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec); асинхронният драйвер може да се свърже с [hio](https://atomgit.com/net3/hio).

## Използване и интерфейси

```rust
//! Демонстрация на създаване и двупосочно кодиране/декодиране на `LinkAddr` и `LinkMeta`.

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // След кодирането адресът трябва да бъде напълно възстановен при декодиране от същия буфер
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // При свързване на връзката статичните метаданни се задават еднократно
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

`LinkAddr` използва единна структура за представяне на различни адреси на връзки: `kind`, `port_hint`, 16 байта `ip` (IPv4 се съхранява като `::ffff:a.b.c.d`) и `scope_id`; кодирането с фиксирана дължина е `ADDR_WIRE_LEN` байта.

`unspec(kind)` създава резервен адрес; `loopback_v4(port)` конструира IPv4 адрес на циклична връзка `127.0.0.1`, подходящ за тестове и базови измервания; `from_socket_addr` / `from_tcp_addr` го конструират от `SocketAddr`; `to_socket_addr` връща резултат само за адреси UDP/TCP; `is_v4_mapped` проверява за IPv4 обособен префикс.

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip` проверяват дали адресът е глобално маршрутизируем, като изключват частни мрежови диапазони, CGNAT, Fake-IP, циклични, link-local и документални адреси; `mpath-pubip` и `mpath-doh` използват същата проверка.

`LinkMeta` е описание, което не се променя след свързването: номер на връзката `id`, тип `kind`, възможности `caps`, максимален размер на пакет `mtu`, максимален брой сегменти за GSO `gso_max_seg` и локален адрес `local`.

### Опционално IP кодиране/декодиране

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)` използват 1-байтов маркер на семейството (`0` / `4` / `6`) + 4/16 байта адрес за кодиране на опционални крайни точки IPv4/IPv6; това се използва повторно в контролните съобщения на `bbb` и `msync`.

### `LinkKind` и `LinkCaps`

`LinkKind` обхваща `UdpV4` / `UdpV6` / `UdpDual`, `TcpV4` / `TcpV6` / `TcpDual`, `Relay`, `Overlay`, `InMemory` и `Custom`; `is_udp` / `is_tcp` / `is_socket` се използват за разклоняване.

`LinkCaps` е 16-битово поле с възможности:

- `BATCH_SEND` / `BATCH_RECV`: пакетно изпращане и приемане.
- `GSO` / `GRO`: разтоварване на сегментиране при изпращане и обединяване при приемане.
- `ECN`: възможност за четене и запис на ECN маркери.
- `IPV6`: IPv6 връзка.
- `LOCAL_ONLY`: достъпна само локално.
- `RELIABLE_STREAM`: надежден и подреден потоков носител, пропуска повторно изпращане на ниво пакет и контрол на претоварването.
- `MULTIPLEX_RELAY`: формат на рамки с мултиплексване през ретранслятор.
- `MAY_FRAGMENT`: не може да се гарантира липса на фрагментиране, затова се пропуска откриване на MTU нагоре.

### `RxMeta`

Метаданни при завършване на приемане: `len` — брой валидни байтове, `src` — адрес на отсрещния край, `gso_seg` — брой обединени сегменти, `ecn` — ECN битове, `head` — отместване на началото на нешифрираните данни и `buf_idx` — индекс на слота. `plain` създава стойност по подразбиране без информация за разтоварване.

### `AsyncLink` и `OwnedBuf`

`OwnedBuf` е абстракция на собствеността върху пулани буфери: `as_slice` / `as_mut_slice`, `clear`, `copy_from`, `try_copy_from` (връща `false`, ако капацитетът не е достатъчен), `truncate`, `capacity`, както и опционално `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend`. `Vec<u8>` вече реализира тази trait.

`AsyncLink<B: OwnedBuf>` не се привързва към runtime и връщаните future-и нямат ограничение `Send`:

- `meta`: връща `&LinkMeta`.
- `send_to(dst, buf)` / `recv_from(buf)`: след изпращане/приемане връщат буфера, резултатът е `(резултат, buf)`.
- `recv_meta_from(buf)`: приема `RxMeta` заедно с данните; `recv_meta_bytes` приема директно в `BytesMut`, а за неподдържани бекенди връща `Unsupported`.
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`: неблокиращи бързи пътища; `None` означава `WouldBlock` или неподдържане.
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`: запазване на пространство за заглавка, инкапсулиране на място и изпращане на вече подготвен буфер.
