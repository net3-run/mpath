# Протокол надёжной многопутевой передачи

`MpSession` — многопутевой автомат состояния надёжной передачи без I/O: вызывающий код подаёт полученные датаграммы и `Instant`, извлекает ожидающие отправки датаграммы. Обмен приветствиями, независимые пространства номеров пакетов на каждом пути, выборочная повторная передача между путями, планирование потоков и управление перегрузкой выполняются внутри автомата.

В рамках одного сеанса для каждого потока можно выбрать канал отправки `Control` / `Highspeed` / `Smooth`; каждый путь поддерживает два канала управления перегрузкой — высокоскоростной и плавный. Пути можно добавлять, выводить, занимать на месте и перепривязывать, что служит для нескольких сетевых адаптеров, роуминга и переключения при сбоях.

Ядро не зависит от асинхронного рантайма. Формат данных повторно использует [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec), алгоритмы управления перегрузкой — [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc), асинхронный драйвер см. [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) и [hio](https://atomgit.com/net3/hio).

## Производительность

${ ./bench/overview.md }

## Использование и интерфейс

```rust
//! Демонстрация: два парных `MpSession` без рантайма на кольцевой очереди в памяти обмениваются данными.

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // Извлекаем ожидающие отправки датаграммы текущего раунда и передаём по пакету оппоненту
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

  // Сервер заранее задаёт локальный порт, клиент активно добавляет путь к серверу
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Взаимный обмен приветствиями, пока обе стороны не перейдут в Active
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // Открываем высокоскоростной упорядоченный поток, записываем и завершаем
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // Движим сборку на стороне оппонента, извлекаем полный блок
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

`new(role, cfg, local_port_li, now)` создаёт сеанс; `state`, `role`, `conv`, `is_active`, `is_closed`, `peer_caps`, `peer_mtu` запрашивают состояние подключения.

Вход данных: `on_datagram(path_id, &[u8], now)` и без копирования `on_datagram_bytes(path_id, Bytes, now)`; возвращаемое значение — число потреблённых байтов. Выход данных: `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)` либо `poll_transmit_into` на `TxSink` для записи непосредственно в пул буферов вызывающего кода. `next_timer(now)` возвращает следующий момент, требующий обслуживания.

Интерфейс потоков: `open_stream(class, ordered)` создаёт поток, `queue_send` / `queue_send_or_return` записывает, `finish_stream` завершает отправку, `poll_chunk` извлекает `Chunk { stream, data, fin }`, `set_stream_class` переключает канал активного потока на месте.

Ненадёжные датаграммы уровня сеанса обрабатываются через `max_datagram_payload`, `queue_datagram` и `poll_datagram`.

### Управление путями

`add_path` / `add_path_with_caps` / `add_path_with_meta` добавляют путь и возвращают его номер. `add_path_with_meta` выбирает начальный MTU и верхний предел зондирования по семейству адресов: IPv4 — старт 1340 байт, предел 1472; IPv6 — старт 1200 байт, предел 1452; указание на гигантские кадры до 8972. При наличии `MAY_FRAGMENT` зондирование вверх пропускается; при поддержке без фрагментации `on_path_emsgsize` сужает верхнюю границу без RTT, затем зондирует вверх по ступеням с ранней остановкой. Если малые пакеты проходят, а крупные теряются последовательно, фиксируется «чёрная дыра»: откат к 1200 и повторное зондирование с отступом 3, 8, 15, 30 с.

- `add_path_at` занимает отведённый слот на месте с новым каналом, сохраняя состояние номеров пакетов линии.
- `retire_path` / `retire_stale_path` выводят указанный или долго не отвечающий путь; `free_path_slot_cnt` запрашивает число освобождаемых слотов.
- `rebind_path` перепривязывает оппонента после изменения адреса; `find_rebind_path` находит пути, доступные для перепривязки.
- `on_path_lost` помечает путь как потерянный; `drain_path` закрывает его после вывода всех пакетов в пути.
- `register_peer_addr` / `is_known_peer` поддерживают список допустимых адресов оппонентов; `observed_addr` / `announce_observed_addr` обрабатывают наблюдаемые NAT-адреса.

### Потоки, перегрузка и датаграммы

`StreamClass` делится на `Control` (сигнализация и каталог), `Highspeed` (фронтальные массовые) и `Smooth` (фоновые и низкая задержка); порядок планирования — `Control > Highspeed > Smooth`, для `Smooth` резервируется минимальная доля против голодания. `set_congestion_mode(mode, now)` переключает режим `mpath-cc` для всех ненадёжных путей.

`PathState` принимает значения `Probe`, `Active`, `Standby`, `Draining`, `Closed`; `is_live` проверяет, может ли путь нести трафик. `CloseReason` различает нормальное закрытие, превышение времени ожидания, занятость, ошибку протокола, отказ, несовпадение версий и несовпадение сеансов.

### Наблюдение

`stats()` возвращает `SessionStats`, содержащий состояние, номер сеанса, число путей, число активных путей, окно и байты в пути, скорость доставки и pacing-скорость, минимальный `srtt`, максимальную задержку в очереди, худший процент потерь, число повторно переданных пакетов, приёмный буфер и очередь отправки.

`path_stat_into(&mut Vec<PathStat>)` заполняет попутные снимки; поля включают `link_idx`, `slot`, `state`, `reliable`, `ipv6`, `remote`, `srtt_us`, `loss_ppm`, `cwnd`, `inflight`, `delivered`, `rx_byte`, `mtu`. `path_bind`, `path_mtu`, `path_srtt`, `path_delivered`, `path_rx_byte` предоставляют выборочные запросы.

### Формат данных и FEC

Модуль `wire` экспортирует 11-байтовый заголовок, комбинированные кадры, типы `AckFrame` / `SackRange`, `Hello` / `HelloAck`, `CloseReason` и `PacketKind` и др., позволяя конструировать или проверять пакеты независимо от сеанса.

Модуль `fec` экспортирует `FecEncoder`, `FecDecoder` и `FecParityFrame`, обеспечивая пакетное кодирование с исправлением ошибок вне сеанса; `fec_group_len` и `fec_parity_cnt` в `MpConfig` управляют соотношением по умолчанию внутри сеанса.

### Конфигурация

| Поле                               | Значение по умолчанию | Описание                                      |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472           | Начальный и максимальный MTU                  |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB        | Окно сеанса                                   |
| `path_max`                         | 32                    | Максимум путей                                |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16             | Задержка и редукция частоты ACK               |
| `keepalive` / `idle_timeout`       | 15 s / 60 s           | Keep-alive и таймаут простоя                  |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0                 | Размер группы FEC и число контрольных пакетов |
| `cc`                               | по умолчанию          | Конфигурация управления перегрузкой путей     |

## Детали оценки производительности

${ ./bench/detail.md }
