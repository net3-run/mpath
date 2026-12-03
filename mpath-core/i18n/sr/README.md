# Многопутни протокол поузданог преноса

`MpSession` је машина стања многопутног поузданог преноса без I/O: позивач доставља примљене датаграме и `Instant`, а издваја датаграме за слање. Руковање, независни простори бројева пакета по путањи, селективно поновно слање преко путања, распоређивање токова и контрола згуснавања обављају се унутар машине стања.

Иста сесија може, по току, да одабере канал за слање `Control` / `Highspeed` / `Smooth`; свака путања одржава два канала контроле згуснавања — брзоредни и глатки; путање могу да се додају, повлаче, преузимају на месту и поново везују, за више мрежних картица, роаминг и преузимање при отказу.

Језгро не зависи од асинхроне извршне средине. Линиски формат поново се користи из [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec), алгоритам згуснавања из [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc), асинхрони погон види [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) и [hio](https://atomgit.com/net3/hio).

## Перформансе

${ ./bench/overview.md }

## Корискење и интерфејс

```rust
//! Илустровано постављање два `MpSession` краја без извршне средине на меморијској петљи, са разменом података.

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // Издваја датаграме за слање за ову рунду, пакети по пакети достављају се другој страни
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

  // Сервер унапред поставља локални порт, клијент активно додаје путању сервера
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Пинг-понг руковања, док обадва не уђу у стање Active
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // Отвара брзи уређени ток, уписује и завршава
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // Покреће реасемблирање на другој страни, издваја комплетне блокове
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

`new(role, cfg, local_port_li, now)` ствара сесију; `state`, `role`, `conv`, `is_active`, `is_closed`, `peer_caps`, `peer_mtu` претражују стање везе.

Улаз података је `on_datagram(path_id, &[u8], now)` и без копирања `on_datagram_bytes(path_id, Bytes, now)`, повратна вредност је потрошени број бајтова. Излаз података је `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)`, или `poll_transmit_into` са `TxSink` за уписивање на месту у баферски пул позивача. `next_timer(now)` враћа следећи тренутак за покеран.

Интерфејс токова: `open_stream(class, ordered)` ствара ток, `queue_send` / `queue_send_or_return` уписује, `finish_stream` завршава слање, `poll_chunk` издваја `Chunk { stream, data, fin }`, `set_stream_class` дозвољава пребацивање активног тока на други канал на месту.

Сесијски ниво непоузданих датаграма обрађују `max_datagram_payload`, `queue_datagram` и `poll_datagram`.

### Управљање путањама

`add_path` / `add_path_with_caps` / `add_path_with_meta` додају путању и враћају број путање. `add_path_with_meta` бира почетни MTU и горњу границу претраге према породици адреса: IPv4 од 1340 бајтова, горња 1472; IPv6 од 1200 бајтова, горња 1452; оглашавање џибујтова до 8972. Са `MAY_FRAGMENT` се прескаче напредна претрага; када се не подржава фрагментација, `on_path_emsgsize` сужава горњу границу без RTT-а, затим напред по корацима ранаг задржавања. Када мали пакети пролазе а велики се узастопно губе, детектује се црна рупа, враћа се на 1200, па се поново претражује са експоненцијалним повлачењем од 3, 8, 15, 30 секунди.

- `add_path_at` преузима на месту повучену слот-позицију новом везом, чувајући стање бројева пакета линије.
- `retire_path` / `retire_stale_path` повлаче наведену или дуготрајно неактивну путању, `free_path_slot_cnt` претражује слободне слотовете.
- `rebind_path` поново везује другу страну након промене адресе, `find_rebind_path` тражи путање за поновну везу.
- `on_path_lost` означава губитак путање, `drain_path` затвара након пражњења пакета у току.
- `register_peer_addr` / `is_known_peer` одржавају прихватљиве адресе друге стране, `observed_addr` / `announce_observed_addr` обрађују NAT посматране адресе.

### Токови, згуснавање и датаграми

`StreamClass` се дели на `Control` (сигналинг и каталог), `Highspeed` (предњи партијски саобраћај) и `Smooth` (позадински и ниска латенција); редослед распоређивања је `Control > Highspeed > Smooth`, `Smooth` чува доњу границу против изглацивања. `set_congestion_mode(mode, now)` пребацује `mpath-cc` режим за све непоуздане путање.

`PathState` је `Probe`, `Active`, `Standby`, `Draining`, `Closed`; `is_live` одређује да ли још може да преноси саобраћај. `CloseReason` разликује нормативно затварање, истек таймаута, заузетост, протоколску грешку, одбијање, неусклађеност верзије и неусклађеност сесије.

### Набљавање

`stats()` враћа `SessionStats`, укључујући стање, број сесије, број путања, број активних путања, прозор и бајтове у току, брзину испоруке и брзину pacing-а, минимални `srtt`, максимално чекање у реду, најгора стопа губитка, број поновљених пакета, примљени бафер и ред за слање.

`path_stat_into(&mut Vec<PathStat>)` попуњава попутану снимку, поља укључују `link_idx`, `slot`, `state`, `reliable`, `ipv6`, `remote`, `srtt_us`, `loss_ppm`, `cwnd`, `inflight`, `delivered`, `rx_byte`, `mtu`. `path_bind`, `path_mtu`, `path_srtt`, `path_delivered`, `path_rx_byte` пружају јединствено претраживање.

### Линиски формат и FEC

Модул `wire` извезава 11-бајтну заглављу пакета, компонујуће фреме, `AckFrame` / `SackRange`, `Hello` / `HelloAck`, `CloseReason` и типове попут `PacketKind`, омогућавајући изградњу или проверу пакета ван сесије.

Модул `fec` извезава `FecEncoder`, `FecDecoder` и `FecParityFrame`, пружајући FEC по групама ван сесије; поља `MpConfig` `fec_group_len` и `fec_parity_cnt` контролишу подразумеване размере у сесији.

### Конфигурација

| Поље                               | Подразумавана вредност | Значење                                  |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472            | Почетни и горњи MTU                      |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB         | Прозор сесије                            |
| `path_max`                         | 32                     | Горња граница путања                     |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16              | Каљена и ретка потврда                   |
| `keepalive` / `idle_timeout`       | 15 s / 60 s            | Keep-alive и неактивни таймаут           |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0                  | FEC група и број контролних пакета       |
| `cc`                               | Подразумавана          | Конфигурација контроле згуснавања путање |

## Детали перформансног мерења

${ ./bench/detail.md }
