# Каналы датаграмм без runtime-данных

Определяет модель канала для транспортного уровня, отстранённую от реализации сокетов: `LinkAddr` / `LinkMeta` описывают адрес, MTU и возможности, а `AsyncLink` / `OwnedBuf` — асинхронные приём и передачу с возвратом владения буфером.

Двигатель многопутевой маршрутизации выбирает канал по `LinkAddr` и на основе `LinkCaps` определяет использование пакетной обработки, GSO, ECN и обнаружения MTU; при этом ему не нужно знать, является ли нижележащий транспорт UDP, TCP, ретрансляция или кольцевой канал в памяти.

Проводной формат реализован в [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec); асинхронный драйвер может подключаться к [hio](https://atomgit.com/net3/hio).

## Использование и интерфейсы

```rust
//! Демонстрация создания и двустороннего кодирования/декодирования `LinkAddr` и `LinkMeta`.

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // После кодирования и последующего декодирования из того же буфера адрес должен быть полностью восстановлен.
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // При привязке канала статические метаданные заполняются один раз.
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

`LinkAddr` представляет различные адреса каналов с помощью единой структуры: `kind`, `port_hint`, 16-байтовый `ip` (IPv4 хранится как `::ffff:a.b.c.d`) и `scope_id`; фиксированная кодировка занимает `ADDR_WIRE_LEN` байт.

`unspec(kind)` создаёт заглушку-адрес; `loopback_v4(port)` формирует IPv4-адрес петли обратной связи `127.0.0.1`, используемый для тестирования и эталонных измерений в петле; `from_socket_addr` / `from_tcp_addr` создают адрес из `SocketAddr`; `to_socket_addr` возвращает результат только для адресов UDP/TCP; `is_v4_mapped` проверяет наличие префикса отображения IPv4.

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip` определяют, является ли адрес глобально маршрутизируемым, исключая частные подсети, CGNAT, Fake-IP, петлевые, link-local и документальные адреса; `mpath-pubip` и `mpath-doh` повторно используют эту проверку.

`LinkMeta` — это неизменяемое после привязки описание: номер канала `id`, тип `kind`, возможности `caps`, максимальный размер пакета `mtu`, максимальное число сегментов GSO `gso_max_seg` и локальный адрес `local`.

### Опциональная кодировка/декодировка IP

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)` используют 1-байтовый маркер семейства (`0` / `4` / `6`) + адрес 4/16 байтов для кодирования опциональных IPv4/IPv6-конечных точек, что позволяет повторно использовать их в управляющих сообщениях `bbb` и `msync`.

### `LinkKind` и `LinkCaps`

`LinkKind` охватывает `UdpV4` / `UdpV6` / `UdpDual`, `TcpV4` / `TcpV6` / `TcpDual`, `Relay`, `Overlay`, `InMemory` и `Custom`; `is_udp` / `is_tcp` / `is_socket` используются для ветвления.

`LinkCaps` — это 16-битные флаги возможностей:

- `BATCH_SEND` / `BATCH_RECV`: пакетная отправка и приём.
- `GSO` / `GRO`: разгрузка сегментации при отправке и агрегация при приёме.
- `ECN`: возможность чтения и записи меток ECN.
- `IPV6`: IPv6-канал.
- `LOCAL_ONLY`: доступен только на локальной машине.
- `RELIABLE_STREAM`: надёжный упорядоченный носитель потока, пропускающий повторную отправку на уровне пакетов и управление перегрузкой.
- `MULTIPLEX_RELAY`: формат мультиплексированных кадров ретранслятора.
- `MAY_FRAGMENT`: невозможность гарантировать отсутствие фрагментации, поэтому пропуск обнаружения MTU на вышестоящих уровнях.

### `RxMeta`

Метаданные завершения приёма: `len` — количество действительных байтов, `src` — адрес удалённой стороны, `gso_seg` — число агрегированных сегментов, `ecn` — биты ECN, `head` — смещение начала открытого текста и `buf_idx` — индекс слота. `plain` создаёт значение по умолчанию без информации об разгрузке.

### `AsyncLink` и `OwnedBuf`

`OwnedBuf` — абстракция владения пулированным буфером: `as_slice` / `as_mut_slice`, `clear`, `copy_from`, `try_copy_from` (при нехватке вместимости возвращает `false`), `truncate`, `capacity`, а также опциональные `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend`. Черта уже реализована для `Vec<u8>`.

`AsyncLink<B: OwnedBuf>` не привязан к runtime; возвращаемый future не имеет ограничения `Send`:

- `meta`: возвращает `&LinkMeta`.
- `send_to(dst, buf)` / `recv_from(buf)`: после отправки/приёма буфер возвращается; возвращается `(результат, buf)`.
- `recv_meta_from(buf)`: возвращает данные вместе с `RxMeta`; `recv_meta_bytes` принимает данные напрямую в `BytesMut`, неподдерживаемые бэкенды возвращают `Unsupported`.
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`: неблокирующий быстрый путь; `None` означает `WouldBlock` или отсутствие поддержки.
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`: резервирует заголовок, инлайново инкапсулирует и отправляет подготовленный буфер.
