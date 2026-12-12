# Координация пробивания NAT, не зависящая от окружения выполнения

`mpath-punch` обеспечивает пробивание двух путей после прохождения NAT: обменивает типы NAT и адреса-кандидаты между сторонами, выбирает стратегию прямого соединения, конусного, симметричного или ретрансляционного типа и после успешного зондирования передаёт канал, пригодный для немедленного использования в сессии; при недоступности UDP можно дополнительно применить одновременное открытие TCP.

Сам по себе crate не взаимодействует с сокетами и часами: весь ввод-вывод выполняется через `PunchHost`, а все сигналы поступают через `PunchSignal`, поэтому одна и та же стратегия может работать как в реальном окружении `hio` в [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio), так и в детерминированном симуляторе [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim).

## Использование и интерфейс

```rust
//! Демонстрация выбора стратегии пробивания по типам NAT обеих сторон и проверки зондирующих пакетов пробивания.

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // Для конусного NAT против предсказуемого симметричного NAT используется предсказание портов симметричной стороны.
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // Зондирующий пакет имеет фиксированный размер 32 байта и содержит magic и проверку CRC32.
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // Противная сторона отвечает Pong, используя собственный nonce.
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

Полный код см. в [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs).

### Выбор стратегии

`select_punch_method(local, remote)` сводит `NatType` обеих сторон к `UdpNatClass` (`Open`, `Cone`, `EasySym`, `HardSym`, `Unknown`), затем по таблице решений определяет `PunchMethod`:

- `Direct`: обе стороны в публичной сети — прямое соединение.
- `Cone`: одна из сторон открытая или обе стороны конусные.
- `SymToCone`: комбинация конусного и симметричного типов.
- `BothEasySym`: обе стороны — симметричные NAT с предсказуемым шагом.
- `TcpSimOpen`: вызывающая сторона при недоступности UDP-пути дополнительно выбирает `TcpPuncher`; таблица решений не возвращает этот вариант.
- `RelayOnly`: одна из сторон неизвестна или имеет жёсткий симметричный тип — возможен только ретрансляционный путь.

### `PunchProfile` и адреса-кандидаты

`PunchProfile` содержит `nat`, шаг предсказания `stride`, `nonce` для разрешения конфликтов и не более `MAX_CANDIDATE_CNT` объектов `Candidate`. `Candidate` состоит из `LinkAddr`, приоритета и признака отражённого адреса. Реализуются `Encode` / `Decode`, поэтому профиль можно напрямую помещать в полезную нагрузку управляющего сообщения.

### `PunchPacket`

Фиксированный 32-байтовый зондирующий пакет: после magic и версии последуют `kind` (`Ping` / `Pong`), `flag`, `session_token`, `sender_nonce`, `seq`; последние 4 байта — CRC32.

- `ping(session_token, sender_nonce, seq)` создаёт зондирующий пакет.
- `pong(local_nonce)` создаёт ответ.
- `encode_to(buf)` записывает данные в буфер и возвращает длину.
- `decode_verify(pkt)` проверяет длину, magic, версию и CRC32.

### `PunchCoordinator`

Полный процесс однократной координации пробивания:

- `negotiate(signal, local, req_id)` обменивается `PunchProfile`, по значению `nonce` определяет `GlareRole` и возвращает профиль удалённой стороны, выбранную стратегию и роль.
- `run_strategy(peer_key, role, ctx, strategy)` выполняет стратегию под защитой механизма отступов, чёрного списка и мьютекса симметричного пробивания, возвращая `Vec<PunchedPath>`.

`resolve_glare` — детерминированное разрешение одновременного инициирования. `PunchBackoff` экспоненциально увеличивает отступ по числу неудач, `PunchBlacklist` временно блокирует противную сторону после серии неудач, а `SymPunchLock` гарантирует, что в любой момент выполняется не более одной тяжёлой операции симметричного пробивания.

### Встроенные стратегии

- `ConePuncher`: после обмена адресами-кандидатами отправляет зондирующие пакеты в обоих направлениях; предназначен для конусных NAT.
- `SymPuncher`: `sym_to_cone()` — для конусного против симметричного, `both_easy_sym()` — для двух предсказуемых симметричных NAT; внутри использует `PortSpray` для рассылки пакетов вблизи предсказанных портов.
- `TcpPuncher`: повторно использует один и тот же локальный порт для одновременного открытия TCP-соединений и проверки подключения.

Все они реализуют `PunchStrategy` и предоставляют `method`, `signal_range`, `initiate` и `respond`, которые вызывает `PunchCoordinator`.

### `PunchHost` и `PunchSignal`

`PunchHost` абстрагирует ввод-вывод и часы: выделение/освобождение буферов, привязка UDP, привязка пула портов, одновременное открытие TCP, задержка, текущее время, отражённые адреса и настройка TTL. Реальные реализации — `HioPunchHost` и `ObfsPunchHost` в `mpath-hio`, симуляторная — `SimPunchHost`.

`PunchSignal` требует лишь отправки и приёма `ControlMsg`. `CtlPunchSignal` позволяет адаптировать любой `mpath_ctl::ControlChannel` в канал сигнализации.

### Связанные crate

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): типы NAT и шаги предсказания.
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl): управляющие сообщения и каналы сигнализации.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): абстракции каналов и адресов.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio): хост для реальных сокетов.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): детерминированный хост и симуляция NAT.
