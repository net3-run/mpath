# Runtime-независима координация на NAT пробиване

`mpath-punch` осигурява свързване на два пътя след NAT: обменя NAT типове и кандидатски адреси между двете страни, избира директна, конусна, симетрична или релейна стратегия и след успешно пробно разследване предава готов за сесия канал; при недостъпност на UDP може да се използва едновременно TCP отваряне.

Самият crate не работи директно със socket и часовник – целият I/O минава през `PunchHost`, цялата сигнализация се инжектира през `PunchSignal`, така че същите стратегии могат да работят както в реалния `hio` runtime [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio), така и в детерминиран симулатор [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim).

## Използване и интерфейс

```rust
//! Илюстрира избор на стратегия за пробиване според NAT типове на двете страни и валидиране на пробни съобщения.

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // Конусен NAT срещу предвидим симетричен NAT използва предвиждане на порта от симетричната страна
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // Пробното съобщение е фиксирано 32 байта, с magic и CRC32 контролна сума
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // Отсрещната страна отговаря с Pong, използвайки собствен nonce
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

Пълният код вижте в [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs).

### Избор на стратегия

`select_punch_method(local, remote)` събира `NatType` на двете страни в `UdpNatClass` (`Open`, `Cone`, `EasySym`, `HardSym`, `Unknown`), после чрез таблица за вземане на решения се получава `PunchMethod`:

- `Direct`: и двете страни са в публична мрежа – директно свързване.
- `Cone`: едната страна е отворена или и двете са конусни.
- `SymToCone`: комбинация конус и симетричен.
- `BothEasySym`: и двете страни са симетрични NAT с предвидим стъпал.
- `TcpSimOpen`: викащата страна избира `TcpPuncher` отделно, когато UDP пътеката е недостъпна – таблицата за решения не връща този метод.
- `RelayOnly`: една от страните е неизвестна или твърдо симетрична – възможно е само чрез релеи.

### `PunchProfile` и кандидатски адреси

`PunchProfile` съдържа `nat`, предвидим стъпал `stride`, `nonce` за разрешаване на конфликти и до `MAX_CANDIDATE_CNT` броя `Candidate`. `Candidate` се състои от `LinkAddr`, приоритет и дали е огледален адрес. Реализира `Encode` / `Decode` и може директно да се постави в натоварването на контролно съобщение.

### `PunchPacket`

Фиксирано 32-байтно пробно съобщение – след magic и версия последователно идват `kind` (`Ping` / `Pong`), `flag`, `session_token`, `sender_nonce`, `seq`; последните 4 байта са CRC32.

- `ping(session_token, sender_nonce, seq)` генерира проба.
- `pong(local_nonce)` генерира отговор.
- `encode_to(buf)` записва и връща дължината.
- `decode_verify(pkt)` валидира дължина, magic, версия и CRC32.

### `PunchCoordinator`

Пълен процес на координация на едно пробиване:

- `negotiate(signal, local, req_id)` обменя `PunchProfile`, според стойността на `nonce` получава `GlareRole` и връща профила на отсрещната страна, избрания метод и роля.
- `run_strategy(peer_key, role, ctx, strategy)` изпълнява стратегията под защита на backoff, черен списък и mutex за симетрично пробиване, връща `Vec<PunchedPath>`.

`resolve_glare` е детерминирано разрешаване на едновременни инициации. `PunchBackoff` прилага експоненциален backoff според броя на провалите, `PunchBlacklist` временно забранява отсрещната страна след последователни провали, `SymPunchLock` гарантира, че едновременно се изпълнява само едно тежко симетрично пробиване.

### Вградени стратегии

- `ConePuncher`: след обмяна на кандидатски адреси изпраща проби в двете посоки, приложим за конусни NAT.
- `SymPuncher`: `sym_to_cone()` за конус срещу симетричен, `both_easy_sym()` за предвидими симетрични NAT на двете страни; вътрешно използва `PortSpray` за пръскане около предвидения порт.
- `TcpPuncher`: повтарно използва един и същ локален порт за едновременно TCP отваряне и проверка на връзката.

Всички те реализират `PunchStrategy`, предоставят `method`, `signal_range`, `initiate` и `respond` и се призовават от `PunchCoordinator`.

### `PunchHost` и `PunchSignal`

`PunchHost` абстрахцира I/O и часовник: alloc/release буфер, bind UDP, bind пул портове, TCP едновременно отваряне, сън, текущо време, огледални адреси и TTL настройки. Реална реализация вижте `HioPunchHost` и `ObfsPunchHost` в `mpath-hio`, симулирана реализация – `SimPunchHost`.

`PunchSignal` изисква само изпращане и получаване на `ControlMsg`. `CtlPunchSignal` може да адаптира произволен `mpath_ctl::ControlChannel` към канал за сигнализация.

### Свързани crate

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): NAT типове и стъпал.
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl): контролни съобщения и канали за сигнализация.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): абстракции за канали и адреси.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：Реален socket хост。
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim)：Детерминиран хост и симулация на NAT。
