# Протокол надійного багатопутового передавання

`MpSession` — це станова машина надійного багатопутового передавання без I/O: викликувач подає отримані датаграми та `Instant` і отримує датаграми, готові до відправки. Рукостискання, незалежний простір нумерації пакетів для кожного шляху, вибіркове повторне передавання між шляхами, розклад потоків та контроль затиску виконуються всередині станної машини.

У межах одного сеансу можна обирати канал відправки `Control` / `Highspeed` / `Smooth` за потоком; кожен шлях підтримує два канали контролю затиску — швидкісний та плавний. Шляхи можна додавати, виводити зі служби, прибирати на місці та переприв'язувати, що призначено для багатьох мережевих адаптерів, роумінгу та аварійного перемикання.

Ядро не залежить від асинхронного середовища виконання. Лінійний формат повторно використовується з [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec), алгоритм затиску — з [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc), асинхронний драйвер — див. [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) та [hio](https://atomgit.com/net3/hio).

## Продуктивність

${ ./bench/overview.md }

## Використання та інтерфейси

```rust
//! Демонстрація створення двох кінців `MpSession` без середовища виконання на пам'ятному кільці зворотного зв'язку та обмін даними.

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // Отримати датаграми для відправки у поточному циклі та передати кожну контрагенту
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

  // Сервер заздалегідь встановлює локальний порт, клієнт активно додає шлях сервера
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Взаємне рукостискання, доки обидва боки не перейдуть у стан Active
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // Відкрити швидкісний впорядкований потік, записати та завершити
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // Запустити рекомбінацію на боці контрагента, отримати повний шматок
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

`new(role, cfg, local_port_li, now)` створює сеанс; `state`, `role`, `conv`, `is_active`, `is_closed`, `peer_caps`, `peer_mtu` — запити стану з'єднання.

Вхід даних — `on_datagram(path_id, &[u8], now)` та безкопійне `on_datagram_bytes(path_id, Bytes, now)`, що повертає кількість спожитих байтів. Вихід даних — `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)` або `poll_transmit_into` через `TxSink` для запису безпосередньо в буферний пул викликувача. `next_timer(now)` повертає наступний момент, коли потрібно запустити таймер.

Інтерфейси потоків: `open_stream(class, ordered)` створює потік, `queue_send` / `queue_send_or_return` — запис, `finish_stream` завершує відправлення, `poll_chunk` отримує `Chunk { stream, data, fin }`, `set_stream_class` дозволяє перемкнути канал на активному потоці на місці.

Недостовірні датаграми рівня сеансу обробляються через `max_datagram_payload`, `queue_datagram` та `poll_datagram`.

### Керування шляхами

`add_path` / `add_path_with_caps` / `add_path_with_meta` додають шлях і повертають ідентифікатор шляху. `add_path_with_meta` обирає початковий MTU та межу дослідження за сім'єю адрес: для IPv4 — від 1340 байт, межа 1472; для IPv6 — від 1200 байт, межа 1452; підказка про великі кадри — до 8972. За наявності `MAY_FRAGMENT` дослідження вгору пропускається; якщо фрагментація не підтримується, `on_path_emsgsize` звужує верхню межу з нульовим RTT, а далі збільшує кроками з раннім зупиненням. Якщо малі пакети проходять нормально, а великі послідовно втрачаються, визначається «чорна діра»: MTU знижується до 1200, після чого повторні дослідження відбуваються з відставанням 3, 8, 15, 30 с.

- `add_path_at` приймає виведений зі служби слот на місці з новою ланкою, зберігаючи стан нумерації пакетів каналу.
- `retire_path` / `retire_stale_path` виводять призначений або давно невідповідаючий шлях зі служби; `free_path_slot_cnt` — запит на кількість вільних слотів.
- `rebind_path` переприв'язує протилежну сторону після зміни адреси; `find_rebind_path` шукає шлях, придатний для переприв'язування.
- `on_path_lost` позначає шлях як втрачений; `drain_path` після вивантаження пакетів у дорозі закриває його.
- `register_peer_addr` / `is_known_peer` підтримують прийнятні адреси протилежної сторони; `observed_addr` / `announce_observed_addr` — обробка спостережуваних адрес NAT.

### Потоки, затиск та датаграми

`StreamClass` поділяється на `Control` (сигналізація та каталог), `Highspeed` (першочерговий масовий потік) та `Smooth` (фонові завдання та низька затримка); порядок розкладання: `Control > Highspeed > Smooth`, для `Smooth` зберігається мінімальна межа від голодування. `set_congestion_mode(mode, now)` перемикає режим `mpath-cc` для всіх ненадійних шляхів.

`PathState` — це `Probe`, `Active`, `Standby`, `Draining`, `Closed`; `is_live` визначає, чи може шлях обслуговувати трафік. `CloseReason` розрізняє нормальне завершення, тайм-аут, зайнятість, помилку протоколу, відмову, невідповідність версії та невідповідність сеансу.

### Спостереження

`stats()` повертає `SessionStats`, що містить стан, номер сеансу, кількість шляхів, кількість активних шляхів, вікно та байти в дорозі, швидкість доставки та швидкість pacing, мінімальний `srtt`, максимальну затримку в черзі, найгірший відсоток втрат пакетів, кількість повторно переданих пакетів, буфер отримання та чергу відправлення.

`path_stat_into(&mut Vec<PathStat>)` заповнює миттєвий знімок по кожному шляху; поля містять `link_idx`, `slot`, `state`, `reliable`, `ipv6`, `remote`, `srtt_us`, `loss_ppm`, `cwnd`, `inflight`, `delivered`, `rx_byte`, `mtu`. `path_bind`, `path_mtu`, `path_srtt`, `path_delivered`, `path_rx_byte` — поодинокові запити.

### Лінійний формат та FEC

Модуль `wire` експортує типи: 11-байтовий заголовок пакета, композиційні кадри, `AckFrame` / `SackRange`, `Hello` / `HelloAck`, `CloseReason` та `PacketKind`, які можна конструювати або перевіряти поза межами сеансу.

Модуль `fec` експортує `FecEncoder`, `FecDecoder` та `FecParityFrame`, що забезпечує групове передове виправлення помилок поза межами сеансу; `fec_group_len` та `fec_parity_cnt` у `MpConfig` керують типовою пропорцією всередині сеансу.

### Конфігурація

| Поле                               | Типове значення | Призначення                                       |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472     | Початковий та максимальний MTU                    |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB  | Вікно сеансу                                      |
| `path_max`                         | 32              | Максимальна кількість шляхів                      |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16       | Затримка та зниження частоти підтверджень         |
| `keepalive` / `idle_timeout`       | 15 s / 60 s     | Тримання з'єднання та тайм-аут бездіяльності      |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0           | Розмір групи FEC та кількість контрольних пакетів |
| `cc`                               | Типово          | Конфігурація контролю затиску шляху               |

## Деталі оцінки продуктивності

${ ./bench/detail.md }
