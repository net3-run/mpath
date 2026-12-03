# Күп юллы ышанычлы тапшыру протоколы

`MpSession` — I/Oсыз күп юллы ышанычлы тапшыру хәл машинасы: чакыручы алган датаграммаларны һәм `Instant`ны җибәрә, җибәрелә торган датаграммаларны ала. Кул алыштыру, һәр юл өчен бәйсез пакет номерлары кыры, юллар аша сайлап кабат тапшыру, агым тәртибе һәм бастыру контроле хәл машинасы эчендә гамәлгә ашырыла.

Бер үк сессиядә агымга карап `Control` / `Highspeed` / `Smooth` җибәрү каналларын сайларга мөмкин; һәр юл югары тизлекле һәм тигезлекле ике бастыру контроле каналын саклый; юлларны өстәргә, чыгаррга, урынында алыштырырга һәм яңадан бәйләргә мөмкин — бу күп карталы сценарыйлар, йөреп йөрү һәм эзләнү өчен кулланыла.

Үзәк ядро асинхрон рантаймга таялмый. Сызык форматы [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) кабат кулланыла, бастыру алгоритмнары [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc) кабат кулланыла, асинхрон җитештерү [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) һәм [hio](https://atomgit.com/net3/hio) кара.

## Тизлек

${ ./bench/overview.md }

## Куллану һәм интерфейс

```rust
//! Хәтердәге кире әйләнү чигендә ике рантаймсыз `MpSession` каршы тарафлары төзелеше һәм мәгълүмат алышын күрсәтә.

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // Бу әйләнәдә җибәрелә торган датаграммаларны алып, пакет буенча каршы тарафка тапшыру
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

  // Сервер җирле портны алдан билгели, клиент актив рәвештә сервер юлын өсти
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Барып кайту кул алыштыру, ике як та Active хәленә кергәнче
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // Тиз тәртипле агым ачып, язу һәм тәмамлау
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // Каршы тарафның кабат җыюын җитештереп, тулы блокны алу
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

`new(role, cfg, local_port_li, now)` сессияне барлыкка китерә; `state`, `role`, `conv`, `is_active`, `is_closed`, `peer_caps`, `peer_mtu` тоташтыру хәлен сорарак.

Мәгълүмат керү ноктасы — `on_datagram(path_id, &[u8], now)` һәм нульле күчерүле `on_datagram_bytes(path_id, Bytes, now)`, кайтарылган кыйммәт кулланылган байтлар саны. Мәгълүмат чыгу ноктасы — `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)`, яки `TxSink` аша `poll_transmit_into` белән чакыручы буферында урынында язу. `next_timer(now)` киләсе җитештерү өчен кирәк моментны кайтара.

Агым интерфейсы: `open_stream(class, ordered)` агым барлыкка китерә, `queue_send` / `queue_send_or_return` яза, `finish_stream` җибәрүне тәмамлый, `poll_chunk` `Chunk { stream, data, fin }` ала, `set_stream_class` актив агымда каналны урынында алыштыра.

Сессия дәрәҗәсендәге ышанычсыз датаграммаларны `max_datagram_payload`, `queue_datagram` һәм `poll_datagram` эшли.

### Юлларны идарә итү

`add_path` / `add_path_with_caps` / `add_path_with_meta` юл өсти һәм юл номеры кайтара. `add_path_with_meta` адрес тигезләнеше буенча башлангыч MTU һәм эзләү чиген сайлый: IPv4 1340 байттан башлый, чиге 1472, IPv6 1200 байттан башлый, чиге 1452, зур кадр күрсәтмәсе 8972гә җитә ала. `MAY_FRAGMENT` белән өскә эзләүне атлаучы; бүленмәү тотканда `on_path_emsgsize` нуль RTT белән югары чикне тарый, аннан платформа һәм иртә туктау адымы белән өскә эзләү. Кечкенә пакетлар нормаль, ә зур пакетлар өзлексез югалгач кара тишек дип билгеләнә, 1200гә төшеп 3, 8, 15, 30 секундтан артык кире тартылып яңадан эзләнә.

- `add_path_at` яңа линия белән чыгарылган слотны урынында ала, линия пакет номер хәлен саклый.
- `retire_path` / `retire_stale_path` билгеләнгән яки озын вакыт җавапсыз юлны чыгара, `free_path_slot_cnt` җыена торган слотларны сорарак.
- `rebind_path` адрес үзгәргәннән соң каршы тарафны яңадан бәйли, `find_rebind_path` яңадан бәйләү мөмкин булган юлны эзли.
- `on_path_lost` юл югалуын билгәли, `drain_path` юлдагы пакетларны бушартканнан соң яба.
- `register_peer_addr` / `is_known_peer` кабул ителә торган каршы тараф адресларын тоташтыра, `observed_addr` / `announce_observed_addr` NAT күзәтелгән адресларын эшли.

### Агымнар, бастыру һәм датаграммалар

`StreamClass` `Control` (сигналлашу һәм каталог), `Highspeed` (алгы планда җыелма) һәм `Smooth` (артык план һәм кечкенә көчәнеш) итеп бүленә; тәртип `Control > Highspeed > Smooth`, `Smooth` ач калудан саклау түбән чиген саклый. `set_congestion_mode(mode, now)` барлык ышанычсыз юлларга `mpath-cc` режимын алыштыра.

`PathState` — `Probe`, `Active`, `Standby`, `Draining`, `Closed`, `is_live` тагын трафик йөртә алуны билгели. `CloseReason` нормаль ябу, вакыт чыгу, йөкләнгән, протокол хатасы, баш тарту, версия туры килмәү һәм сессия туры килмәүне аера.

### Күзәтү

`stats()` `SessionStats` кайтара, хәл, сессия номеры, юллар саны, актив юллар саны, тәрәзә һәм юлдагы байтлар, тапшыру тизлеге һәм pacing тизлеге, иң кечкенә `srtt`, иң зур чик көчәнеше, иң начар пакет югалту дәрәҗәсе, кабат тапшырылган пакетлар саны, алу буферы һәм җибәрү чиге үз эченә ала.

`path_stat_into(&mut Vec<PathStat>)` юл буйлап сурәтләрне тутыра, кырларда `link_idx`, `slot`, `state`, `reliable`, `ipv6`, `remote`, `srtt_us`, `loss_ppm`, `cwnd`, `inflight`, `delivered`, `rx_byte`, `mtu` бар. `path_bind`, `path_mtu`, `path_srtt`, `path_delivered`, `path_rx_byte` берәм кыр сорарак бирә.

### Сызык форматы һәм FEC

`wire` модуле 11 байтлык пакет башы, берләштерелә торган кадрлар, `AckFrame` / `SackRange`, `Hello` / `HelloAck`, `CloseReason` һәм `PacketKind` кебек төрләрне чыгара, сессиядән башка пакетлар төзергә яки тикшерергә мөмкин.

`fec` модуле `FecEncoder`, `FecDecoder` һәм `FecParityFrame` чыгара, сессиядән тыш төркем алгы яклау бирә; `MpConfig`ның `fec_group_len` һәм `fec_parity_cnt` сессия эчендәге тәкъдим ителгән нисбәтне контроль итә.

### Конфигурация

| Кыр                                | Тәкъдим ителгән кыйммәт | Мәгънә                                 |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472             | Башлап һәм югары чик MTU               |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB          | Сессия тәрәзәсе                        |
| `path_max`                         | 32                      | Юл чиге                                |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16               | Көчәнешле һәм ешлык киметү тәстидике   |
| `keepalive` / `idle_timeout`       | 15 s / 60 s             | Тормозлау һәм буш вакыт чыгу           |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0                   | FEC төркеме һәм тикшерү пакетлары саны |
| `cc`                               | Тәкъдим ителгән         | Юл бастыру контроле конфигурациясе     |

## Тизлек бәяләү тәфсилләре

${ ./bench/detail.md }
