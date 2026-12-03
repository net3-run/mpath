# Көп жолды қолданымды жеткізу протоколы

`MpSession` — I/O-сыз көп жолды қолданымды жеткізу күй машинасы: шақырушы қабылданған датаграммаларды және `Instant`-ты жібереді, шығатын датаграммаларды алады. Қол алысу, жолдар бойынша тәуелсіз пакет нөмірлер кеңістігі, жолдар арасындағы таңдауымен қайта жіберу, ағын жоспарлау және конгенді басқару — бәрі күй машинасының ішінде орындалады.

Бір сессия ағын бойынша `Control` / `Highspeed` / `Smooth` жіберу арналарын таңдай алады; әр жол жоғары жылдамдық пен тегіс — екі конгенді басқару арнасын ұстайды; жолдар қосу, қызметтен шығару, орында өтіп алу және қайта байлау арқылы қолданылады — бұл көп желі карталары, жағалық және ариялық ауысу үшін.

Ядро асинхронды runtime-ға тәуелсіз. Сызықтық формат [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) арқылы қайта пайдаланылады, конген алгоритмі [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc) арқылы қайта пайдаланылады, асинхронды драйверлер [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) мен [hio](https://atomgit.com/net3/hio) қараңыз.

## Өнімділік

${ ./bench/overview.md }

## Қолдану және интерфейстер

```rust
//! Жад loopback кезегінде runtime-сыз екі `MpSession` тарабын құрып, деректерді алмасудың мысалы.

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // Бұл турдағы жіберуге дайын датаграммаларды алып, пакет-пакет қарсы тарапқа тапсыру
  let mut q = VecDeque::new();
  src.poll_transmit(now, &mut |_, buf| {
    q.push_back(buf.to_vec());
    buf.len()
  });
  while let Some(pkt) = q.pop_front() {
    if dst.path_cnt() == 0 && (dst.role() == Role::Server || dst.is_known_peer(src_addr)) {
      let _ = dst.add_path_with_caps(0, src_addr, LinkCaps::NONE, now);
    }
    let _ = dst.on_datagram(0, &pkt, now);
  }
}

fn main() -> aok::Result<()> {
  let mut now = Instant::now();
  let cli_addr = LinkAddr::loopback_v4(40001);
  let srv_addr = LinkAddr::loopback_v4(40002);

  // Сервер жергілікті портты алдын ала орнайды, клиент сервер жолын белсенді қосады
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Екі тарап та Active күйге дейін қол алысу айлабасуын орындау
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // Жоғары жылдамдықты реттелген ағынды ашып, жазу және аяқтау
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // Қарсы тараптағы жинақтауды іске қосып, толық бөлікті алу
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if let Some(chunk) = server.poll_chunk() {
      assert_eq!(chunk.data.as_ref(), b"hello mp");
      break;
    }
    now += Duration::from_millis(2);
  }

  client.close(CloseReason::Normal, now);
  pump(&mut client, &mut server, cli_addr, now);
  Ok(())
}
```

### `MpSession`

`new(role, cfg, local_port_li, now)` арқылы сессия жасалады; `state`, `role`, `conv`, `is_active`, `is_closed`, `peer_caps`, `peer_mtu` арқылы қосылым күйін тексереді.

Дерек кірісі — `on_datagram(path_id, &[u8], now)` және нөлдік көшіру қолданатын `on_datagram_bytes(path_id, Bytes, now)`, қайтаратын мән — жұмсалған байт саны. Дерек шығысы — `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)`, немесе `TxSink` арқылы `poll_transmit_into` бойынша шақырушының буферлік қорына орында жазу. `next_timer(now)` келесі іске қосу уақытын қайтарады.

Ағын интерфейсі: `open_stream(class, ordered)` ағын жасайды, `queue_send` / `queue_send_or_return` жазады, `finish_stream` жіберуді аяқтайды, `poll_chunk` `Chunk { stream, data, fin }` бөлігін алады, `set_stream_class` белсенді ағында арнады орында ауыстыра алады.

Сессия деңгейіндегі қолданымсыз датаграммаларды `max_datagram_payload`, `queue_datagram` және `poll_datagram` өңдейді.

### Жолдарды басқару

`add_path` / `add_path_with_caps` / `add_path_with_meta` жол қосып, жол нөмірін қайтарады. `add_path_with_meta` мекенжай отбасы бойынша бастапқы MTU мен зондтау шегін таңдайды: IPv4 — 1340 байттан бастап, шегі 1472; IPv6 — 1200 байттан бастап, шегі 1452; жұмақ пакеттер кезеңінде 8972-ге дейін. `MAY_FRAGMENT` болса, жоғары зондтауды өткізіп жібереді; фрагменттену қолданылмаса, `on_path_emsgsize` арқылы нөл RTT-мен жоғарғы шекті тарылтады, содан кейін аумақ және ерте тоқтату қадамдарымен жоғары зондтайды. Кіші пакеттер қалыпты, ал зор пакеттер үздіксіз жоғалса, қара тесік анықталады, 1200-ге дейін төмендетіп, 3, 8, 15, 30 секундтық кешігумен қайта зондтайды.

- `add_path_at` жаңа байланыспен қызметтен шығарылған слотты орында өтіп алады, жол пакет нөмірі күйін сақтайды.
- `retire_path` / `retire_stale_path` нақты немесе ұзақ уақыт жауап бермеген жолды қызметтен шығарады; `free_path_slot_cnt` қайта қолдануға болатын слоттарды сұрайды.
- `rebind_path` мекенжай өзгергеннен кейін қарсы тарапты қайта байлайды; `find_rebind_path` қайта байлауға жарамды жолды іздейді.
- `on_path_lost` жол жоғалғанын белгілейді; `drain_path` жолдағы пакеттерді істеп тастағаннан кейін жабады.
- `register_peer_addr` / `is_known_peer` қабылданатын қарсы тарап мекенжайларын ұстайды; `observed_addr` / `announce_observed_addr` NAT бақыланған мекенжайларын өңдейді.

### Ағындар, конген және датаграммалар

`StreamClass` `Control` (сығнау және каталог), `Highspeed` (алдыңғы жоспардағы дөп) және `Smooth` (артқы жоспардағы және төмен кешігу) болып бөлінеді; жоспарлау реті `Control > Highspeed > Smooth`, `Smooth` ашаршылықтан қорғау төменгі шегін сақтайды. `set_congestion_mode(mode, now)` қолданымсыз барлық жолдар үшін `mpath-cc` режимін ауыстырады.

`PathState` — `Probe`, `Active`, `Standby`, `Draining`, `Closed`; `is_live` трафик жүктемесін әлі көтере алады деп айқындайды. `CloseReason` қалыпты жабу, мерзім өту, қызып, протокол қатесі, қабылданбау, нұсқа сәйкессіздігі және сессия сәйкессіздігін ажыратады.

### Бақылау

`stats()` `SessionStats` қайтарады, ішінде: күй, сессия нөмірі, жолдар саны, белсенді жолдар саны, терезе және жолдағы байттар, жеткізу жылдамдығы және pacing жылдамдығы, минималды `srtt`, максималды кезекке тұру кешігуі, ең нашар жоғалту деңгейі, қайта жіберілген пакеттер саны, қабылдау буфері және жіберу кезегі.

`path_stat_into(&mut Vec<PathStat>)` жолдар бойынша сноткапты толтырады, өрістер: `link_idx`, `slot`, `state`, `reliable`, `ipv6`, `remote`, `srtt_us`, `loss_ppm`, `cwnd`, `inflight`, `delivered`, `rx_byte`, `mtu`. `path_bind`, `path_mtu`, `path_srtt`, `path_delivered`, `path_rx_byte` жекелеген мәлімет сұрауларын қамтамасыз етеді.

### Сызықтық формат және FEC

`wire` модулі 11 байтты пакет шапкасын, құрастыруға болатын кадрларды, `AckFrame` / `SackRange`, `Hello` / `HelloAck`, `CloseReason` және `PacketKind` типтерін экспорттайды, сессиядан тыс дерек пакеттерін құру немесе тексеруге мүмкіндік береді.

`fec` модулі `FecEncoder`, `FecDecoder` және `FecParityFrame` экспорттайды, сессиядан тыс топтық алдын ала қателерді түзету қамтамасыз етеді; `MpConfig`-тің `fec_group_len` және `fec_parity_cnt` сессия ішіндегі үлгі пропорциясын басқарады.

### Конфигурация

| Өріс                               | Үлгі мән       | Мағынасы                                  |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472    | Бастапқы және шек MTU                     |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB | Сессия терезесі                           |
| `path_max`                         | 32             | Жолдар шегі                               |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16      | Кешіктірілген және жиілігі азайған растау |
| `keepalive` / `idle_timeout`       | 15 s / 60 s    | Тірі ұстау және бос кезең мерзімі         |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0          | FEC тобы мен тексеру пакеттері саны       |
| `cc`                               | Үлгі           | Жол конгенді басқару конфигурациясы       |

## Өнімділік бағалау мәліметтері

${ ./bench/detail.md }
