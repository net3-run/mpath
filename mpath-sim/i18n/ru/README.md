# Детерминированная сеть и эмулятор NAT

`mpath-sim` позволяет протоколам с несколькими путями работать исключительно в памяти: виртуальные часы продвигают дискретные события, шлюз NAT с 9 состояниями определяет сопоставления и фильтрацию, а каналы в соответствии с конфигурацией накладывают задержку, потери пакетов и ограничение скорости. Один и тот же код за миллисекунды завершает моделирование минутных сценариев WAN с воспроизводимыми результатами.

Он не привязывается к реальным сетевым адаптерам и не зависит от асинхронного рантайма. Через `SimWorld` он предоставляет узлы, сокеты, каналы и хосты для пробивания, что позволяет юнит-тестам и регрессионным сценариям управлять ими напрямую.

## Использование и интерфейс

```rust
//! Демонстрация завершения рукопожатия и передачи одного потока в детерминированной виртуальной сети.

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // Фиксированное зерно делает потери пакетов, джиттер и временные метки полностью воспроизводимыми
  let world = SimWorld::new(0x2026_1201);
  let profile = LinkProfile {
    prop_delay: Duration::from_millis(40),
    ..Default::default()
  };
  let cli_node = world.add_node(NatType::FullCone, Ipv4Addr::new(198, 51, 100, 1), profile);
  let srv_node = world.add_node(
    NatType::OpenInternet,
    Ipv4Addr::new(198, 51, 100, 2),
    profile,
  );

  // Привязка виртуального сокета и получение публичного адреса сервера
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Каждый шаг продвигает виртуальное время на 2 мс, пока обе стороны не завершат рукопожатие
  let step = Duration::from_millis(2);
  while !cli.is_active() || !srv.is_active() {
    drive_session_pair(
      &world,
      &mut cli,
      &mut srv,
      from_ref(&cli_link),
      from_ref(&srv_link),
      step,
    );
    if world.elapsed() > Duration::from_secs(10) {
      return Err(io::Error::other("handshake timeout").into());
    }
  }

  // Отправка потока и его чтение на противоположной стороне, завершение с FIN
  let stream = cli.open_stream(StreamClass::Highspeed, true);
  cli.queue_send(stream, Bytes::from_static(b"hello mpath-sim"))?;
  cli.finish_stream(stream)?;

  let mut got = Vec::new();
  while got.is_empty() {
    drive_session_pair(
      &world,
      &mut cli,
      &mut srv,
      from_ref(&cli_link),
      from_ref(&srv_link),
      step,
    );
    while let Some(chunk) = srv.poll_chunk() {
      got.extend_from_slice(&chunk.data);
    }
    if world.elapsed() > Duration::from_secs(10) {
      return Err(io::Error::other("transfer timeout").into());
    }
  }
  println!("Виртуальное время {:?} получено {} байт", world.elapsed(), got.len());
  Ok(())
}
```

Полный код см. в [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs).

### `SimWorld`

`SimWorld::new(seed)` создаёт клонируемый дескриптор мира; одинаковые зерно и последовательность операций дают одинаковые результаты.

- `add_node` / `add_node_with_nat`: добавляет узел и поведение NAT, возвращает идентификатор узла.
- `bind_socket` / `bind_socket_with_mtu`: привязывает виртуальный UDP- или TCP-сокет к узлу.
- `node_pub_addr`: возвращает публичный адрес узла после сопоставления через NAT.
- `set_node_profile` / `set_socket_profile`: заменяет параметры канала.
- `set_blackout` / `set_socket_blackout`: имитирует обрыв канала.
- `rebind_nat`: заставляет узел сменить публичный IP, моделируя сценарий роуминга.
- `node_stat`: считывает накопленные счётчики приёма и передачи, потерь пакетов и ECN.
- `now` / `elapsed` / `advance_by` / `step`: продвигают виртуальное время.
- `enable_pcap` / `take_pcap`, `enable_trace` / `take_trace`: захват пакетов и трассировка заголовков каждого пакета.

### `LinkProfile`

Описывает физические и операторские характеристики однонаправленного канала; значения по умолчанию задают чистый канал с задержкой 20 мс:

- `prop_delay`, `jitter`: задержка распространения и равномерный джиттер.
- `bw_bps`, `queue_byte_cap`: пропускная способность узкого места DropTail и максимальный размер очереди.
- `policer_bps`, `policer_burst_byte`, `policer_peak_bps`, `policer_peak_burst_byte`, `policer_ecn`: одно- или двухскоростной ограничитель token bucket, отбрасывающий пакеты или устанавливающий метку ECN.
- `loss_ppm`, `ge_enter_ppm`, `ge_stay_ppm`: независимые потери пакетов и пакетные потери по модели Гилберта—Эллиотта.
- `reorder_ppm`, `reorder_delay`, `heavy_tail_ppm`, `heavy_tail_delay`: переупорядочение пакетов и всплески задержки с тяжёлым хвостом.
- `ack_compress_span`: объединение небольших ACK.
- `blackout`, `block_udp`, `mtu`: обрыв канала, блокировка только UDP и чёрная дыра MTU пути.
- `codel_target`, `codel_interval`, `codel_ecn`: активное управление очередью CoDel.
- `tcp_rto`: время ожидания повторной передачи после потери сегмента в надёжном TCP-канале.

`SimLinkStat` суммирует по каждому направлению количество переданных и полученных байтов/пакетов, а также причины потерь — случайные, связанные с очередью, ограничителем token bucket, NAT, MTU, CoDel и чёрными дырами — вместе с метками ECN и счётчиками повторных передач TCP.

### `SimNat`

`SimNat` — шлюз с реальным состоянием, маршрутизирующий в соответствии с `NatType`: для конусного NAT поддерживает сопоставления, не зависящие от конечной точки, для симметричного NAT выделяет порты по кортежу назначения, а также реализует фильтрацию входящих пакетов: не зависящую от конечной точки, зависящую от адреса и зависящую от порта. `with_port_range` сужает или расширяет диапазон сопоставляемых портов, что позволяет создавать сценарии с жёсткой симметрией.

### Управление сессиями

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`: продвигает приём, передачу и таймеры пары сессий.
- `drive_flow_li(world, flow_li, step)`: одновременно продвигает несколько групп `SimFlow`, совместно использующих один узел с ограниченной пропускной способностью.
- `run_pair(world, future_a, future_b, max_sim_dur)`: параллельно опрашивает два future в виртуальном времени; подходит для асинхронных процессов, таких как пробивание.

### Пробивание и ретрансляция

`world.host(node_id)` возвращает `SimPunchHost`, реализующий `mpath_punch::PunchHost`, что позволяет реальным стратегиям пробивания работать на симулируемых узлах. `SimControlPair::new(world, ep_a, ep_b, one_way)` создаёт пару каналов управления с задержкой распространения, одновременно реализующую `ControlChannel` и `PunchSignal`.

`RelayLink::new(inner, relay_addr, peer_addr, channel)` добавляет к любому каналу 4-байтовый заголовок `ChannelData` и мультиплексирует ретранслируемый трафик по каналам; `RelayQueue::push_drop_oldest` и `PushOutcome` предоставляют ограниченную очередь и политику отбрасывания, а `ChannelDataHdr` отвечает за кодирование и декодирование заголовков.

### Захват пакетов и трассировка

`PcapWriter` позволяет записывать данные в формате libpcap для анализа в Wireshark; `SimPacketTrace` фиксирует узел, тип пакета, порядковый номер и длину каждого отправленного пакета, что используется для проверки накладных расходов и доли FEC.

### Связанные crate

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：тестируемая сессия sans-I/O.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：абстракции каналов связи и буферов.
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat)：определения типов NAT.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：запуск стратегии пробивания на симулированном хосте.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：реализация той же сессии в реальном окружении выполнения.
