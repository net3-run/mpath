# Датаграмний канал, незалежний від середовища виконання

Для транспортного рівня визначено модель каналу, відокремлену від реалізації сокетів: `LinkAddr` / `LinkMeta` описують адресу, MTU та можливості, а `AsyncLink` / `OwnedBuf` — асинхронне надсилання й отримання з поверненням права власності.

Багатошляховий рушій вибирає канал за `LinkAddr`, а за `LinkCaps` визначає пакетну обробку, GSO, ECN і виявлення MTU, не потребуючи знати, чи нижній рівень — UDP, TCP, ретрансляція чи loopback у пам’яті.

Формат передавання реалізовано в [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec); асинхронний драйвер можна підключити до [hio](https://atomgit.com/net3/hio).

## Використання та інтерфейси

```rust
//! Демонструє створення та двостороннє кодування й декодування `LinkAddr` і `LinkMeta`.

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // Після кодування декодування з того самого буфера має повністю відновити адресу
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // Під час прив’язування каналу статичні метадані заповнюються один раз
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

`LinkAddr` уніфікованим компонуванням представляє адреси різних каналів: `kind`, `port_hint`, 16 байтів `ip` (IPv4 зберігається як `::ffff:a.b.c.d`) і `scope_id`; фіксоване кодування — `ADDR_WIRE_LEN` байтів.

`unspec(kind)` створює адресу-заповнювач; `loopback_v4(port)` будує IPv4-адресу зворотного зв’язку `127.0.0.1` для тестів і еталонних вимірювань loopback; `from_socket_addr` / `from_tcp_addr` створюють зі `SocketAddr`; `to_socket_addr` повертає результат лише для адрес UDP/TCP; `is_v4_mapped` визначає префікс IPv4-відображення.

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip` визначають, чи адреса глобально маршрутизована, виключаючи приватні підмережі, CGNAT, Fake-IP, loopback, link-local і документаційні адреси; `mpath-pubip` і `mpath-doh` повторно використовують цю перевірку.

`LinkMeta` — це опис, що не змінюється після прив’язування: номер каналу `id`, тип `kind`, можливості `caps`, ліміт одного пакета `mtu`, максимальна кількість сегментів GSO `gso_max_seg` і локальна адреса `local`.

### Необов’язкове кодування й декодування IP

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)` кодують необов’язкові кінцеві точки IPv4/IPv6 за допомогою 1-байтового маркера сімейства (`0` / `4` / `6`) + 4/16-байтової адреси; їх повторно використовують керувальні повідомлення `bbb` і `msync`.

### `LinkKind` і `LinkCaps`

`LinkKind` охоплює `UdpV4` / `UdpV6` / `UdpDual`, `TcpV4` / `TcpV6` / `TcpDual`, `Relay`, `Overlay`, `InMemory` і `Custom`; `is_udp` / `is_tcp` / `is_socket` використовуються для розгалуження.

`LinkCaps` — це `u16` з бітами можливостей:

- `BATCH_SEND` / `BATCH_RECV`: пакетне надсилання й отримання.
- `GSO` / `GRO`: розвантаження сегментації на передачі та агрегація на прийомі.
- `ECN`: читання й запис позначок ECN.
- `IPV6`: канал IPv6.
- `LOCAL_ONLY`: доступний лише на локальному вузлі.
- `RELIABLE_STREAM`: надійний упорядкований потоковий носій; пропускає повторне передавання на рівні пакетів і контроль перевантаження.
- `MULTIPLEX_RELAY`: формат кадрів мультиплексування ретранслятора.
- `MAY_FRAGMENT`: не гарантує відсутність фрагментації; пропускає виявлення MTU вищого рівня.

### `RxMeta`

Метадані завершення отримання: `len` — кількість дійсних байтів, `src` — адреса віддаленої сторони, `gso_seg` — кількість агрегованих сегментів, `ecn` — біти ECN, `head` — зміщення початку відкритих даних і `buf_idx` — індекс слота. `plain` створює значення за замовчуванням без інформації про розвантаження.

### `AsyncLink` і `OwnedBuf`

`OwnedBuf` — це абстракція права власності для буфера з пулу: `as_slice` / `as_mut_slice`, `clear`, `copy_from`, `try_copy_from` (повертає `false`, якщо місткість недостатня), `truncate`, `capacity`, а також необов’язкові `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend`. `Vec<u8>` уже реалізує цей трейт.

`AsyncLink<B: OwnedBuf>` не прив’язаний до середовища виконання; повернені future не мають обмеження `Send`:

- `meta`: повертає `&LinkMeta`.
- `send_to(dst, buf)` / `recv_from(buf)`: після надсилання чи отримання повертає буфер; результат — `(результат, buf)`.
- `recv_meta_from(buf)`: додає `RxMeta`; `recv_meta_bytes` приймає безпосередньо в `BytesMut`, а непідтримуваний бекенд повертає `Unsupported`.
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`: неблокувальний швидкий шлях; `None` означає `WouldBlock` або відсутність підтримки.
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`: резервування заголовка, інкапсуляція на місці та надсилання вже підготовленого буфера.
