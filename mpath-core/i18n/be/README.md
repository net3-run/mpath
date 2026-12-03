# Мультышляхавы пратакол надзейнай перадачы

`MpSession` — машына станоў мультышляхавой надзейнай перадачы без I/O: кліент перадае атрыманыя датаграмы і `Instant`, атрымлівае датаграмы, што чакаюць адпраўкі. Установа злучэння, незалежныя прасторы нумароў пакетаў для кожнага шляху, выбарачная паўторная перадача паміж шляхамі, размеркаванне патокаў і кіраванне перагрузам выконваюцца ўнутры машыны станоў.

У межах адной сесіі для кожнага патоку можна выбраць канал перадачы `Control` / `Highspeed` / `Smooth`; для кожнага шляху падтрымліваюцца два каналы кіравання перагрузам — высоkahастасны і плавны. Шляхі можна дадаваць, выводзіць, займаць на месцы і перапрывязваць, што выкарыстоўваецца для некалькіх сеткавых адаптараў, рэгістрацыі і пераключэння пры аварыі.

Ядро не залежыць ад асінхроннага рухавіка. Лінейны фармат абапіраецца на [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec), алгарытмы кіравання перагрузам — на [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc), асінхронны рухавік — см. [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) і [hio](https://atomgit.com/net3/hio).

## Прадукцыйнасць

${ ./bench/overview.md }

## Выкарыстанне і інтэрфейсы

```rust
//! Дэманстрацыя: стварэнне двух супрацьлеглых `MpSession` без рухавіка на памяннай зворатнай чарзе і абмен дадзенымі.

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // Атрымаць датаграмы, што чакаюць адпраўкі ў бягучым крузе, і перадаць іх па асобным пакету супрацьлегу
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

  // Сервар заздалегідзь усталявае лакальны порт; кліент актыўна дадае шлях да сервара
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Разбярок па рукі, пакуль абедзве стараны не перайдуць у стан Active
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // Адкрыць высоkahастасны ўпарадкаваны паток, запісаць і завершыць
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // Урагачваць рэканструкцыю на супрацьлеглым бок, атрымаць цэлы блок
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

`new(role, cfg, local_port_li, now)` стварае сесію; `state`, `role`, `conv`, `is_active`, `is_closed`, `peer_caps`, `peer_mtu` даюць доступ да стану злучэння.

Уваход для дадзеных — `on_datagram(path_id, &[u8], now)` і безкапіравальны `on_datagram_bytes(path_id, Bytes, now)`; значэнне вяртання — колькасць спатрэбленых бакоў. Выхад для дадзеных — `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)`, або `poll_transmit_into` з `TxSink` для запісу на месцы ў пул буфераў кліента. `next_timer(now)` вяртае наступны момант, калі патрэбна ўрагачваць.

Інтэрфейс патокаў: `open_stream(class, ordered)` стварае паток, `queue_send` / `queue_send_or_return` запісвае, `finish_stream` завершае адпраўку, `poll_chunk` выбірае `Chunk { stream, data, fin }`, `set_stream_class` дазваляе перамацаваць канал актыўнага патока на месцы.

Сяровыя нянадзейныя датаграмы абслугоўваюцца праз `max_datagram_payload`, `queue_datagram` і `poll_datagram`.

### Кіраванне шляхамі

`add_path` / `add_path_with_caps` / `add_path_with_meta` дадаюць шлях і вяртаюць нумар шляху. `add_path_with_meta` па сям'і адрасаў вызначае пачатковы MTU і верхнюю мяжу даследавання: IPv4 — з 1340 бакоў, мяжа 1472; IPv6 — з 1200 бакоў, мяжа 1452; пасцярэнне пра гіганцкія рамкі можа дасягаць 8972. Пры `MAY_FRAGMENT` даследаванне ўгару прапускаецца; калі падтрымліваецца рэжым без фрагментавання, `on_path_emsgsize` без RTT звужае верхнюю мяжу, потым даследуе ўгару паступовымі крокамі з раннім спыненнем. Калі малыя пакеты працуюць нармальна, а вялікія страчваюцца паслядоўна, вызначаецца чорная дзірка: пасля па ніжэй да 1200 даследаванне паўторнаецца з рэцэсам 3, 8, 15, 30 с.

- `add_path_at` з'яўляе новае звязанне на месцы выведзенага слота, захоўваючы стан нумароў пакетаў лініі.
- `retire_path` / `retire_stale_path` выводзяць з экспуатацыі прызначаны або доўга без адказу шлях; `free_path_slot_cnt` паказвае колькасць перавыбраць слотаў.
- `rebind_path` перапрывязвае супрацьлегу пасля змянення адраса; `find_rebind_path` знаходзіць шляхі для перапрывязкі.
- `on_path_lost` пазначае шлях як страчаны; `drain_path` закрывае пасля выкарыстання ўсіх пакетаў у дарозе.
- `register_peer_addr` / `is_known_peer` падтрымліваюць прынятыя адрасы супрацьлеглых; `observed_addr` / `announce_observed_addr` абяхоўваюць адрасы, назіраныя праз NAT.

### Патoki, перагрузка і датаграмы

`StreamClass` падзяляецца на `Control` (сігналізацыя і каталогі), `Highspeed` (прамы масавы паток) і `Smooth` (фон і нізкая затрымка); парадок размеркавання — `Control > Highspeed > Smooth`, для `Smooth` захоўваецца мінімальны ліміт ад голаду. `set_congestion_mode(mode, now)` пераключае рэжым `mpath-cc` для ўсіх нянадзейных шляхоў.

Станы `PathState`: `Probe`, `Active`, `Standby`, `Draining`, `Closed`; `is_live` паказвае, ці можа шлях яшчэ прымаць трафік. `CloseReason` адрознівае нармальнае закрыццё, часовае ліміт, занята, памылка пратакола, адмова, няўдадаванне версій і няўдадаванне сесій.

### Назіраванне

`stats()` вяртае `SessionStats`, які ўключае стан, нумар сесіі, колькасць шляхоў, колькасць актыўных шляхоў, вокна і бакі ў дарозе, хуткасць дастаўкі і хуткасць pacing, мінімальны `srtt`, максімальная затрымка ў чарзе, найгоршы каэфіцыент страты пакетаў, колькасць паўторных пакетаў, прымаючы буфер і чарга адпраўкі.

`path_stat_into(&mut Vec<PathStat>)` папаўняе снэпшоты па кожным шляху; палі ўключаюць `link_idx`, `slot`, `state`, `reliable`, `ipv6`, `remote`, `srtt_us`, `loss_ppm`, `cwnd`, `inflight`, `delivered`, `rx_byte`, `mtu`. `path_bind`, `path_mtu`, `path_srtt`, `path_delivered`, `path_rx_byte` даюць асобныя запыты.

### Лінейны фармат і FEC

Модуль `wire` экспартуе 11-бакавую галаўку пакета, кампазіруемыя рамкі, `AckFrame` / `SackRange`, `Hello` / `HelloAck`, `CloseReason` і `PacketKind` і іншыя тыпы; дазваляе ствараць або праверяць пакеты без сесіі.

Модуль `fec` экспартуе `FecEncoder`, `FecDecoder` і `FecParityFrame`, забяспечваючы групавую перадважную памочную кодзіроўку па-за сесіяй; `fec_group_len` і `fec_parity_cnt` у `MpConfig` кіруюць стандартнымі прапорцыямі ў межах сесіі.

### Канфігурацыя

| Паля                               | Стандартнае значэнне | Значэнне                                          |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472          | Пачатковы і максімальны MTU                       |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB       | Вокна сесіі                                       |
| `path_max`                         | 32                   | Ліміт шляхоў                                      |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16            | Затрымка і рэдкасць пацверджанняў                 |
| `keepalive` / `idle_timeout`       | 15 s / 60 s          | Захаванне злучэння і часовае ліміт бездзейнасці   |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0                | Даўжыня FEC-групы і колькасць кантрольных пакетаў |
| `cc`                               | Па змаўчанні         | Канфігурацыя кіравання перагрузам шляху           |

## Дэталі ацэнкі прадукцыйнасці

${ ./bench/detail.md }
