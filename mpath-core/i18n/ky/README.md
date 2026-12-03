# Көп маршруттуу ишенимдүү өткөрүү протоколу

`MpSession` — I/O колдонбогон көп маршрутуу ишенимдүү өткөрүү абал машинасы: чалгуч алынган датаграммаларды жана `Instant` маанесин берет, жөнөтүүгө даяр датаграммаларды алат. Туштасуу, ар бир жол боюнча өзүнчө пакет номерлери мейкиндиги, жолдор аралыгындагы тандалма кайра жөнөтүү, агымды жөндөө жана конгестияны башкаруу абал машинасынын ичинде аткарылат.

Бир эле сессияда агымга ылайык `Control` / `Highspeed` / `Smooth` жөнөтүү каналын тандап болот, ар бир жол югоскоростуу жана тегиз эки конгестия башкаруу каналын сактайт; жолду кошуу, иштен алуу, ордунан алмоолуу жана кайра байланыштыруу аркылуу бир нече тармак картасы, кыймылдагуу жана ишикемдөө үчүн колдонулат.

Негиздеринде асинхрондуу runtime колдонулбайт. Сыз форматы [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) кайра колдонулат, конгестия алгоритми [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc) кайра колдонулат, асинхрондуу башкаруучу [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) жана [hio](https://atomgit.com/net3/hio) боюнча.

## Өнүмдүүлүк

${ ./bench/overview.md }

## Колдонуу жана интерфейс

```rust
//! Эстутумдагы loopback катмарда эки runtime-сыз `MpSession` тараптарын түзүп, маалымат алмашууну көрсөтөт.

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // Бул циклде жөнөтүүгө даяр датаграммаларды алып, пакет-пакет карама-каршы тарапка берет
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

  // Сервер жергиликтүү портту алдын ала коёт, клиент сервердин жолун өзү кошот
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Катуу-кайтма туштасуу, эки тарап тең Active абалына киргенче
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // Югоскоростуу тартиптүү агымды ачып, жазып жана аяктайт
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // Карама-каршы тарапты кайра курууга башкарып, толук бөлүктү алат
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

`new(role, cfg, local_port_li, now)` сессияны түзөт; `state`, `role`, `conv`, `is_active`, `is_closed`, `peer_caps`, `peer_mtu` байланыш абалын сурайт.

Маалымат кирүүсү — `on_datagram(path_id, &[u8], now)` жана нулль-копиялоо `on_datagram_bytes(path_id, Bytes, now)`, кайтаруу мааниси жуткан байттардын саны. Маалымат чыгуусу — `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)`, же `TxSink`тин `poll_transmit_into` менен чалгучтун buffer пулуна ордунан жазуу. `next_timer(now)` кийинки башкаруу учурун кайтарат.

Агым интерфейси: `open_stream(class, ordered)` агымды түзөт, `queue_send` / `queue_send_or_return` жазат, `finish_stream` жөнөтүүнү аяктайт, `poll_chunk` `Chunk { stream, data, fin }` алат, `set_stream_class` активдүү агымды ордунан башка каналга которот.

Сессия деңгээлиндеги ишенимсиз датаграммаларды `max_datagram_payload`, `queue_datagram` жана `poll_datagram` иштейт.

### Жолдорду башкаруу

`add_path` / `add_path_with_caps` / `add_path_with_meta` жолду кошулат жана жол номерин кайтарат. `add_path_with_meta` дарек фамилиясы боюнча башталгыч MTU жана издөө чегин тандайт: IPv4 1340 байттан баштап, жогорку чек 1472, IPv6 1200 байттан баштап, жогорку чек 1452, чоң кадр кесип 8972ге чейин жетет. `MAY_FRAGMENT` болсо жогору издөөнү өткөрөт; бөлүнбөө колдонулса `on_path_emsgsize` нөл RTT менен жогорку чекти тарытат, андан кийин деңиз деңгээли жана жаман токтоо кадамы менен жогору издейт. Кичине пакеттер кадимки, чоң пакеттер үзгүлтүктүү жоголсо кара чуңку аныкталып, 1200гө түшүрүп, 3, 8, 15, 30 секундтуу кечигүү менен кайра издөө жүргүзүлөт.

- `add_path_at` жаңы канал менен иштен алынган слотту ордунан алып, линия пакет номерлери абалын сактайт.
- `retire_path` / `retire_stale_path` белгиленген же узак убакыт жооп бербеген жолду иштен алат, `free_path_slot_cnt` бошотула турган слотторду сурайт.
- `rebind_path` дарек өзгөргөндөн кийин карама-каршы тарапты кайра байланыштырат, `find_rebind_path` кайра байланыштырууга жарактуу жолду издейт.
- `on_path_lost` жол жоголганын белгилейт, `drain_path` жолдогу пакеттерди бошоткондон кийин жагат.
- `register_peer_addr` / `is_known_peer` кабыл алына турган карама-каршы тарап даректерин сактайт, `observed_addr` / `announce_observed_addr` NAT байкоо даректерин иштейт.

### Агым, конгестия жана датаграммалар

`StreamClass` `Control` (сигналдоо жана каталог), `Highspeed` (алдынкы массалык) жана `Smooth` (аркылык жана төмөн кечигүү) дегенге бөлүнөт; жөндөө иретти `Control > Highspeed > Smooth`, `Smooth` ачкачылыктын алдын алуу үчүн төмөн чекти сактайт. `set_congestion_mode(mode, now)` ишенимдүү эмес баардык жолдор үчүн `mpath-cc` режимин которот.

`PathState` `Probe`, `Active`, `Standby`, `Draining`, `Closed` болот, `is_live` трафикти дагы ташый алабасын аныктайт. `CloseReason` кадимки жабуу, убакыт ашып кетүү, бөлүнбөстүк, протокол катасы, четтетүү, версия шайкешпестиги жана сессия шайкешпестигин бөлүп көрсөтөт.

### Байкоо

`stats()` `SessionStats` кайтарат, абал, сессия номери, жолдордун саны, активдүү жолдордун саны, терезе жана жолдогу байттар, жеткирүү ылдамдыгы жана pacing ылдамдыгы, минимум `srtt`, максимум сапар кечигүү, эң начар пакет жоголуу пайызы, кайра жөнөтүлгөн пакеттердин саны, кабыл алуу buffer жана жөнөтүү queue камтылат.

`path_stat_into(&mut Vec<PathStat>)` ар бир жол боюнча snapshot толтурайт, талаалар `link_idx`, `slot`, `state`, `reliable`, `ipv6`, `remote`, `srtt_us`, `loss_ppm`, `cwnd`, `inflight`, `delivered`, `rx_byte`, `mtu` камтылат. `path_bind`, `path_mtu`, `path_srtt`, `path_delivered`, `path_rx_byte` жеке талаалар боюнча сурап берет.

### Сыз форматы жана FEC

`wire` модулу 11 байттуу пакет башын, бириктириле турган кадрларды, `AckFrame` / `SackRange`, `Hello` / `HelloAck`, `CloseReason` жана `PacketKind` типтерин экспорттойт, сессиядан ажырап пакет курашы же текшерүүгө мүмкүндүк берет.

`fec` модулу `FecEncoder`, `FecDecoder` жана `FecParityFrame` экспорттойт, сессиядан сыртка группа боюнча алгачкы катаны түзөөнү берет; `MpConfig`тун `fec_group_len` жана `fec_parity_cnt` сессия ичиндеги үнсүз пропорцияны башкарат.

### Конфигурация

| Талаа                              | Үнсүз маані    | Мааниси                                               |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472    | Башталгыч жана жогорку MTU                            |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB | Сессия терезеси                                       |
| `path_max`                         | 32             | Жолдордун жогорку чегі                                |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16      | Кечигүү жана төмөндөтүлгөн тастыктоо                  |
| `keepalive` / `idle_timeout`       | 15 s / 60 s    | Тирүүлүктү сактоо жана бош учурдагы убакыт ашып кетүү |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0          | FEC группа жана текшерүү пакеттеринин саны            |
| `cc`                               | Үнсүз          | Жол конгестия башкаруу конфигурациясы                 |

## Өнүмдүүлүк өлчөөнүн деталдары

${ ./bench/detail.md }
