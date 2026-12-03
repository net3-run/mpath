# Протокол за надежен мултипътен трансфер

`MpSession` е машина на състоянието за надежен мултипътен трансфер без I/O: извикващата страна подава приетите данграми и `Instant` и извися пакети, очакващи изпращане. Ръкостискане, независим номерен обхват на пакетите за всеки път, селективна повторна изпратка между пътища, планиране на потоци и контрол на задръстването се извършват вътре в машината на състоянието.

В една и съща сесия може да се избере канал за изпращане `Control` / `Highspeed` / `Smooth` на ниво поток; всеки път поддържа два канала за контрол на задръстването – бърз и гладък; пътищата могат да се добавят, изваждат, поемат на място и се пресвързват за много мрежови адаптери, роуинг и превключване при отказ.

Ядрото не зависи от асинхронен рантайм. Кабелният формат се взима от [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec), алгоритмите за задръстване – от [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc), асинхронният драйв – в [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) и [hio](https://atomgit.com/net3/hio).

## Производителност

${ ./bench/overview.md }

## Използване и интерфейс

```rust
//! Демонстрира създаването на два `MpSession` крайчета без рантайм върху паметен loopback ред и обмена на данни между тях.

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // Извися данграмните пакети, очакващи изпращане в този кръг, и ги подава пакет по пакет на партньора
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

  // Сървърът предварително задава локален порт, клиентът активно добавя пътя на сървъра
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Взаимно ръкостискане, докато и двете страни влязат в Active
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // Отваря бърз пореден поток, записва и приключва
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // Подръжва прегрупироване на партньорската страна, извися цели блокове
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

`new(role, cfg, local_port_li, now)` създава сесия; `state`, `role`, `conv`, `is_active`, `is_closed`, `peer_caps`, `peer_mtu` опитват състоянието на връзката.

Вход на данните е `on_datagram(path_id, &[u8], now)` и нулевото копиране `on_datagram_bytes(path_id, Bytes, now)`, връщаната стойност е броят на консумираните байтове. Изход на данните е `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)` или `poll_transmit_into` на `TxSink` за запис на място в пула за буферизация на извикващата страна. `next_timer(now)` връща следващия момент, изискващ поддържане.

Интерфейс на потоците: `open_stream(class, ordered)` създава поток, `queue_send` / `queue_send_or_return` записват, `finish_stream` приключва изпращането, `poll_chunk` извися `Chunk { stream, data, fin }`, `set_stream_class` превключва канала на активен поток на място.

Ненадеждните данграмни пакети на ниво сесия се обработват чрез `max_datagram_payload`, `queue_datagram` и `poll_datagram`.

### Управление на пътищата

`add_path` / `add_path_with_caps` / `add_path_with_meta` добавят път и връщат номера му. `add_path_with_meta` избира начален MTU и горна граница на проучването според адресното семейство: IPv4 – от 1340 байта, горна граница 1472; IPv6 – от 1200 байта, горна граница 1452; индикативен гигантски кадър до 8972. При `MAY_FRAGMENT` проучването нагоре се пропуска; при подкрепа без фрагментация `on_path_emsgsize` стеснява горната граница с нулев RTT, после се проучва нагоре етап по етап с интервали за ранно спиране. Ако малките пакети минават нормално, а големите се губят последователно, се определя черна дупка – спуска се обратно до 1200 и се проучва отново с отстъпки от 3, 8, 15 и 30 секунди.

- `add_path_at` поема извадения слот на място с нова връзка, запазвайки състоянието на номерата на пакетите на линията.
- `retire_path` / `retire_stale_path` изваждат посочен или дълго безотговорен път; `free_path_slot_cnt` опитва свободните за събиране слотове.
- `rebind_path` пресвързва партньора след промяна на адреса; `find_rebind_path` търси път, готов за пресвързване.
- `on_path_lost` маркира загубен път; `drain_path` затваря след източване на пакетите в движение.
- `register_peer_addr` / `is_known_peer` поддържат допустимите адреси на партньора; `observed_addr` / `announce_observed_addr` обработват адресите, наблюдавани през NAT.

### Потоци, задръстване и данграмни пакети

`StreamClass` се дели на `Control` (сигнализиране и каталози), `Highspeed` (преден план, пакетно) и `Smooth` (заден план и ниска латентност); редът на планирането е `Control > Highspeed > Smooth`, при което `Smooth` запазва долна граница против гладуване. `set_congestion_mode(mode, now)` превключва режима на `mpath-cc` за всички ненадеждни пътища.

`PathState` е `Probe`, `Active`, `Standby`, `Draining`, `Closed`; `is_live` определя дали все още може да поема трафик. `CloseReason` разграничава нормално затваряне, изтичане на време, заетост, грешка в протокола, отказ, несъвпадение на версия и несъвпадение на сесия.

### Наблюдение

`stats()` връща `SessionStats`, съдържащ състояние, номер на сесия, брой пътища, брой активни пътища, прозорец и байтове в движение, скорост на доставка и pacing скорост, минимален `srtt`, максимално задръжание в опашката, най-лош процент загуба на пакети, брой повторни изпратки, приемокачен буфер и изпраточна опашка.

`path_stat_into(&mut Vec<PathStat>)` попълва мигновена снимка по пътища; полетата са `link_idx`, `slot`, `state`, `reliable`, `ipv6`, `remote`, `srtt_us`, `loss_ppm`, `cwnd`, `inflight`, `delivered`, `rx_byte`, `mtu`. `path_bind`, `path_mtu`, `path_srtt`, `path_delivered`, `path_rx_byte` осигуряват поелементен достъп.

### Кабелен формат и FEC

Модулът `wire` експортира 11-байтов пакетен хедър, съставяеми рамки, типове `AckFrame` / `SackRange`, `Hello` / `HelloAck`, `CloseReason` и `PacketKind` – могат да се изграждат или проверяват пакети извън сесия.

Модулът `fec` експортира `FecEncoder`, `FecDecoder` и `FecParityFrame` – предоставя групово предвидно коригиране извън сесията; `fec_group_len` и `fec_parity_cnt` в `MpConfig` контролират основното съотношение вътре в сесията.

### Конфигурация

| Поле                               | Основна стойност | Значение                                            |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472      | Начален и горен лимит на MTU                        |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB   | Прозорец на сесията                                 |
| `path_max`                         | 32               | Максимален брой пътища                              |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16        | Забавено и с намалена честота потвърждение          |
| `keepalive` / `idle_timeout`       | 15 s / 60 s      | Поддържане на връзка и бездействащ timeout          |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0            | FEC групова дължина и брой паритетни пакети         |
| `cc`                               | Основен          | Конфигурация на контрола на задръстването по пътища |

## Детайли за оценка на производителността

${ ./bench/detail.md }
