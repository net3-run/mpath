# Жұмыс істеу кезінде деректер хабарламалары жоқ канал

Тасымалдау қабаты үшін сокеттерден ажыратылған канал моделін анықтау: `LinkAddr` / `LinkMeta` мекенжайды, MTU мен мүмкіндіктерді сипаттайды, ал `AsyncLink` / `OwnedBuf` меншік құқығын қайтару арқылы асинхронды жіберу мен қабылдауды сипаттайды.

Көп жолды қозғалтқыш каналды `LinkAddr` бойынша таңдайды, ал топтама өңдеу, GSO, ECN және MTU анықтау шешімдерін `LinkCaps` бойынша қабылдайды; негізінде UDP, TCP, ретрансляция немесе жад ішіндегі қайта айналым екенін білудің қажеті жоқ.

Сызық форматы [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) арқылы жүзеге асырылады; асинхронды драйверді [hio](https://atomgit.com/net3/hio) жүйесімен біріктіруге болады.

## Пайдалану және интерфейстер

```rust
//! `LinkAddr` мен `LinkMeta` нысандарын құру және оларды жіберіп-қабылдау кезінде кодтау/ашуды көрсету.

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // Кодтаудан кейін сол буферден ашқанда, мекенжай толық қалпына келуі керек
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // Каналды байлау кезінде статикалық метадеректер бір рет толтырылады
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

### `LinkAddr` және `LinkMeta`

`LinkAddr` түрлі канал мекенжайларын бірыңғай құрылыммен бейнелейді: `kind`, `port_hint`, 16 байттық `ip` (IPv4 үшін `::ffff:a.b.c.d` түрінде сақталады) және `scope_id`; тұрақты ұзындықтағы кодтау көлемі — `ADDR_WIRE_LEN` байт.

`unspec(kind)` орынбасар мекенжай жасайды; `loopback_v4(port)` тестілеу мен ішкі айналым эталондары үшін `127.0.0.1` IPv4 ішкі айналым канал мекенжайын құрастырады; `from_socket_addr` / `from_tcp_addr` `SocketAddr` негізінде құрастырады; `to_socket_addr` тек UDP/TCP мекенжайлары үшін нәтиже қайтарады; `is_v4_mapped` IPv4 карталанған префиксті анықтайды.

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip` мекенжайдың әлемдік деңгейде бағытталатынын анықтайды, жеке желі сегменттерін, CGNAT, Fake-IP, ішкі айналым, каналдық жергілікті және құжаттама мекенжайларын есепке алмайды; `mpath-pubip` пен `mpath-doh` осы тексеру жиынтығын қайта пайдаланады.

`LinkMeta` — байланғаннан кейін өзгермейтін сипаттама: канал идентификаторы `id`, түрі `kind`, мүмкіндіктері `caps`, бір пакеттің ең үлкен көлемі `mtu`, GSO-ның ең көп сегмент саны `gso_max_seg` және жергілікті мекенжай `local`.

### Опциялық IP кодтау/ашу

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)` 1 байттық отбасы белгісін (`0` / `4` / `6`) және 4/16 байттық мекенжай кодтауын пайдаланып, опциялық IPv4/IPv6 ұштарын кодтайды; бұл `bbb` мен `msync`-тің басқару беті хабарламаларында қайта пайдаланылады.

### `LinkKind` және `LinkCaps`

`LinkKind` `UdpV4` / `UdpV6` / `UdpDual`, `TcpV4` / `TcpV6` / `TcpDual`, `Relay`, `Overlay`, `InMemory` және `Custom` түрлерін қамтиды; `is_udp` / `is_tcp` / `is_socket` тармақталу үшін пайдаланылады.

`LinkCaps` — `u16` түріндегі мүмкіндік биттері:

- `BATCH_SEND` / `BATCH_RECV`: топтама түрінде жіберу және қабылдау.
- `GSO` / `GRO`: жіберу кезінде сегменттеуді жүктемеу және қабылдау кезінде біріктіру.
- `ECN`: ECN белгілерін оқу және жазу мүмкіндігі.
- `IPV6`: IPv6 каналы.
- `LOCAL_ONLY`: тек жергілікті қолдануға жарамды.
- `RELIABLE_STREAM`: сенімді және ретті ағын тасымалдаушысы; пакет деңгейіндегі қайта жіберу мен қысым басқаруын өткізіп жібереді.
- `MULTIPLEX_RELAY`: ретрансляциялық мультиплекстеу кадр форматы.
- `MAY_FRAGMENT`: фрагменттелмеуіне кепілдік жоқ; жоғары деңгейдегі MTU анықтауын өткізіп жібереді.

### `RxMeta`

Қабылдау аяқталуы туралы метадеректер: `len` — жарамды байт саны, `src` — қарсы жақ мекенжайы, `gso_seg` — біріктірілген сегменттер саны, `ecn` — ECN биттері, `head` — ашық мәтіннің бастапқы ығысуы және `buf_idx` — ұяшық индексі. `plain` жүктемеу ақпараты жоқ стандартты мәнді құрастырады.

### `AsyncLink` және `OwnedBuf`

`OwnedBuf` — буферлер пулындағы меншік құқығының абстракциясы: `as_slice` / `as_mut_slice`, `clear`, `copy_from`, `try_copy_from` (сыйымдылық жетпесе `false` қайтарады), `truncate`, `capacity`, сондай-ақ опциялық `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend`. `Vec<u8>` осы сипаттаманы қазірдің өзінде жүзеге асырған.

`AsyncLink<B: OwnedBuf>` жұмыс істеу уақытына байланбайды және қайтаратын future-да `Send` шектеуі болмайды:

- `meta`: `&LinkMeta` қайтарады.
- `send_to(dst, buf)` / `recv_from(buf)`: жіберу немесе қабылдаудан кейін буферді қайтарып, `(нәтиже, buf)` қайтарады.
- `recv_meta_from(buf)`: `RxMeta` метадеректерімен бірге қабылдайды; `recv_meta_bytes` деректерді тікелей `BytesMut` ішіне қабылдайды, ал қолдауланбайтын артқы жақтар `Unsupported` қайтарады.
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`: кедергісіз жылдам жолдар; `None` — `WouldBlock` немесе қолдау жоқ дегенді білдіреді.
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`: бастапқы бөлікті резервтеу, буферді орнында қаптау және дайындалған буферді жіберу.
