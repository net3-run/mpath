# Протоколи интиқоли боварпазир аз рӯйи роҳҳои бисёр

`MpSession` — машинаи ҳолатии интиқоли боварпазир аз рӯйи роҳҳои бисёр, бе I/O аст: даъваткунанда датаграммаҳои гирифташударо бо `Instant` пеш меорад ва датаграммаҳои интиқоронишударо мебарорад. Дастмехшавӣ, фазои рақами бастаҳои мустақили ҳар роҳ, такроркунии селективӣ байни роҳҳо, тақсимоти охирҳо ва идоракунии таҳаммул ҳама дар дохили ин машинаи ҳолат анҷом меёбанд.

Дар як сессия барои ҳар охир `Control` / `Highspeed` / `Smooth` роҳи фиристоданро интихоб кардан мумкин аст; ҳар роҳ ду роҳи идоракунии таҳаммулро нигоҳ медорад: тез ва ҳамвор. Роҳҳо метавонанд илова шаванд, бекор карда шаванд, ҷойи ҷориро иваз кунанд ва аз нав пайваст шаванд — барои бисёр NIC, роҳравӣ ва гозариши осеб.

Ядро аз иҷрогари асинхрон вобаста нест. Фармати хатӣ [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec)-ро такрор истифода мебарад, алгоритми таҳаммул [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc)-ро такрор истифода мебарад, ҳаракатдиҳии асинхронро дар [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) ва [hio](https://atomgit.com/net3/hio) дида мешавад.

## Ифтиқор

${ ./bench/overview.md }

## Истифода ва сатҳ

```rust
//! Намоиш: ду ҳамоҳанги `MpSession` бе иҷрогарро дар навриси баргаштӣ дар хотира созӣ ва ободонии маълумот.

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // Ин датаграммаҳои навбатии интиқоронишударо мебарорад, ба ҳар баста тарафи дигар супурда мешавад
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

  // Сервис порти маҳаллӣро пешакӣ танзим мекунад, муштарак фаъолӣ роҳи сервиси илова мекунад
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Дастмехшавии боркунӣ, то ҳарду ба ҳолати Active расанд
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // Охири тезу тартибро кушодан, навиштан ва тамом кардан
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // Тарафи дигарро ба барқарорӣ ида мекунад, қисмҳои пурраро мебарорад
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

`new(role, cfg, local_port_li, now)` сессияро месозад; `state`, `role`, `conv`, `is_active`, `is_closed`, `peer_caps`, `peer_mtu` ҳолати пайвастро меҷӯянд.

Дарвозаи дахли маълумот `on_datagram(path_id, &[u8], now)` ва бе нусхабардории `on_datagram_bytes(path_id, Bytes, now)` аст, қиммат баромад шумораи байтҳои истеъмолшуда аст. Дарвозаи хуруҷи маълумот `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)` аст, ё бо `TxSink` аз `poll_transmit_into` ба ҳавзи хобори даъваткунанда мустақим навиштан. `next_timer(now)` лаҳзаи ояндаи ҳаракатдиҳишро бармеояд.

Интерфеси охирҳо: `open_stream(class, ordered)` охирро месозад, `queue_send` / `queue_send_or_return` навис, `finish_stream` фиристоданро тамом мекунад, `poll_chunk` `Chunk { stream, data, fin }`-ро мебарорад, `set_stream_class` охири фаъолро ҷойи ҷорӣ ба роҳи дигар иваз мекунад.

Датаграммаҳои набоварпазири сессиявӣ бо `max_datagram_payload`, `queue_datagram` ва `poll_datagram` кор карда мешаванд.

### Идоракунии роҳҳо

`add_path` / `add_path_with_caps` / `add_path_with_meta` роҳ илова мекунад ва рақами роҳро бармеояд. `add_path_with_meta` бо вобастагӣ ба оилаи суроға, MTU-и ибодӣ ва болоии санҷишро интихоб мекунад: барои IPv4 аз 1340 байт бо болоии 1472, барои IPv6 аз 1200 байт бо болоии 1452, ишораи кадди калон то 8972. Бо `MAY_FRAGMENT` санҷиши болоӣ ғайрифаъол карда мешавад; агар қисмкунӣ дастгирӣ шавад, `on_path_emsgsize` болоеро безарии RTT танзим мекунад, баъд бо платформа ва қадрамадди бозгашти барвақт боло мебарояд. Агар бастаҳои хурд муқаррарӣ бошанд ва бастаҳои калон пайдарпай гум шаванд, чоҳи сиёҳ муайян карда мешавад, ба 1200 паст меорад ва бо бозгаштҳои 3, 8, 15, 30 сония аз нав санҷиш мекунад.

- `add_path_at` бо роҳи нав слоти бекоркардашударо ҷойи ҷорӣ иваз мекунад, ҳолати рақами бастаҳои роҳро нигоҳ медорад.
- `retire_path` / `retire_stale_path` роҳи муайяншуда ё роҳеро ки дарозвақт бе ҷавоб бошад, бекор мекунад; `free_path_slot_cnt` слотҳои барқароршударо меҷӯяд.
- `rebind_path` пас аз дигаргунии суроға тарафи дигарро пайваст мекунад; `find_rebind_path` роҳҳои пайвастшавиданро меҷӯяд.
- `on_path_lost` роҳи гумшударо нишон медиҳад; `drain_path` пас аз тоза кардани бастаҳои дар роҳпӯш мекушояд.
- `register_peer_addr` / `is_known_peer` суроғаҳои қабулшавандаи тарафи дигарро нигоҳ медоранд; `observed_addr` / `announce_observed_addr` суроғаҳои назорати NAT-ро кор мекунанд.

### Охирҳо, таҳаммул ва датаграммаҳо

`StreamClass` ба `Control` (сигналинг ва каталог), `Highspeed` (пешсаф, дастаҷупур) ва `Smooth` (замина ва таъхирпаст) тақсим мешавад; тартиби тақсимот `Control > Highspeed > Smooth` аст, `Smooth` минтақаи пешгирӣ аз ғизои нестро нигоҳ медорад. `set_congestion_mode(mode, now)` барои ҳамаи роҳҳои набоварпазир ҳолати `mpath-cc`-ро иваз мекунад.

`PathState` ҳамаи `Probe`, `Active`, `Standby`, `Draining`, `Closed` аст; `is_live` муайян мекунад оё ҳанӯз трафикро бор бардорад. `CloseReason` байни пӯши муқаррарӣ, таъхир, машғулат, хатои протокол, радшавӣ, номувофиқати версия ва номувофиқати сессия фарқ мекунад.

### Назорат

`stats()` `SessionStats`-ро бармеояд, ки ҳолат, рақами сессия, шумораи роҳҳо, шумораи роҳҳои фаъол, равӣ ва байтҳои дар роҳ, суръати расонидан ва суръати pace, хурдтарин `srtt`, бузургтарин таъхир дар наврис, бадтарин суръати гумшавии бастаҳо, шумораи бастаҳои такроркунӣ, хобори гирифтан ва навриси фиристоданро дарбар мегирад.

`path_stat_into(&mut Vec<PathStat>)` сурати ҳар роҳро пур мекунад; майдонҳо `link_idx`, `slot`, `state`, `reliable`, `ipv6`, `remote`, `srtt_us`, `loss_ppm`, `cwnd`, `inflight`, `delivered`, `rx_byte`, `mtu`-ро дарбар мегиранд. `path_bind`, `path_mtu`, `path_srtt`, `path_delivered`, `path_rx_byte` сохтори ягонаро пешниҳод мекунанд.

### Фармати хатӣ ва FEC

Модули `wire` сари 11-байтии баста, кадрҳои муттаҳидшаванда, `AckFrame` / `SackRange`, `Hello` / `HelloAck`, `CloseReason` ва `PacketKind`-ро бароварда мекунад; метавонад бастаҳоро бе вобастагӣ ба сессия созӣ ё санҷиш кунад.

Модули `fec` `FecEncoder`, `FecDecoder` ва `FecParityFrame`-ро бароварда мекунад, ислоҳи пешвози гурӯҳӣро дар беруни сессия пешниҳод мекунад; `fec_group_len` ва `fec_parity_cnt` дар `MpConfig` таносуби муқаррариро дар дохили сессия танзим мекунанд.

### Танзимот

| Майдон                             | Қиммати муқаррарӣ | Маъно                                       |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472       | MTU-и ибодӣ ва болоии                       |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB    | Равии сессия                                |
| `path_max`                         | 32                | Болоии роҳҳо                                |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16         | Таъхир ва камкунии басомади тасдиқ          |
| `keepalive` / `idle_timeout`       | 15 s / 60 s       | Нигоҳ доштани зинда ва таъхир ороиш         |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0             | Ҷузъи бастабандӣ ва шумораи бастаҳои санҷиш |
| `cc`                               | Муқаррарӣ         | Танзими идоракунии таҳаммули роҳ            |

## Детали тафтиши ифтиқор

${ ./bench/detail.md }
