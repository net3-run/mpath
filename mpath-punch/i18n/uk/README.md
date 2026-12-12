# Координація NAT-пробивання, незалежна від середовища виконання

`mpath-punch` відповідає за встановлення двох маршрутів через NAT: обмін типами NAT і кандидатами адрес обох сторін, вибір стратегії — прямого, конусного, симетричного або ретрансляційного режиму, і передача сесії готового ланцюга після успішної діагностики; якщо UDP недоступний, можна перейти на одночасне відкриття TCP.

Сам crate не торкається сокетів і годинників: увесь I/O здійснюється через `PunchHost`, увесь сигнальний зв'язок — через ін'єкцію `PunchSignal`, тому одна й та сама стратегія може працювати як на реальному середовищі виконання `hio` [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio), так і в детермінованому симуляторі [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim).

## Використання та інтерфейс

```rust
//! Демонстрація вибору стратегії пробивання за типами NAT обох сторін та перевірки діагностичних пакетів.

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // Для конусного NAT у поєднанні з передбачуваним симетричним NAT використовується передбачення портів на симетричній стороні
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // Діагностичний пакет фіксований у 32 байти, з magic-послідовністю та контрольною сумою CRC32
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // Протилежна сторона відповідає Pong зі своїм nonce
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

Повний код див. [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs).

### Вибір стратегії

`select_punch_method(local, remote)` зводить типи `NatType` обох сторін до `UdpNatClass` (`Open`, `Cone`, `EasySym`, `HardSym`, `Unknown`), після чого за таблицею рішень визначається `PunchMethod`:

- `Direct`: обидві сторони в публічному адресному просторі — пряме з'єднання.
- `Cone`: хоча б одна сторона відкрита або обидві — конусні.
- `SymToCone`: комбінація конусного та симетричного NAT.
- `BothEasySym`: обидві сторони — симетричний NAT з передбачуваним кроком.
- `TcpSimOpen`: викликач окремо обирає `TcpPuncher`, якщо UDP-шлях недоступний; таблиця рішень не повертає цього значення.
- `RelayOnly`: хоча б одна сторона невідома або жорстко симетрична — лише ретрансляція.

### `PunchProfile` та кандидати адрес

`PunchProfile` містить `nat`, крок передбачення `stride`, `nonce` для вирішення конфліктів, а також до `MAX_CANDIDATE_CNT` об'єктів `Candidate`. `Candidate` складається з `LinkAddr`, пріоритету та позначки, чи адреса є відображеною. Реалізовано `Encode` / `Decode`, тому об'єкт можна безпосередньо вкладати в навантаження контрольного повідомлення.

### `PunchPacket`

Фіксований діагностичний пакет на 32 байти: після magic-послідовності та версії послідовно йдуть `kind` (`Ping` / `Pong`), `flag`, `session_token`, `sender_nonce`, `seq`, а останні 4 байти — CRC32.

- `ping(session_token, sender_nonce, seq)` формує зондування.
- `pong(local_nonce)` формує відповідь.
- `encode_to(buf)` записує та повертає довжину.
- `decode_verify(pkt)` перевіряє довжину, magic, версію та CRC32.

### `PunchCoordinator`

Координує повний цикл одного пробивання:

- `negotiate(signal, local, req_id)` обмінюється `PunchProfile`, за розміром `nonce` визначає `GlareRole` та повертає віддалений profile, вибраний метод і роль.
- `run_strategy(peer_key, role, ctx, strategy)` виконує стратегію під захистом відступу, чорного списку та взаємновиключного замка симетричного пробивання, повертає `Vec<PunchedPath>`.

`resolve_glare` — детерміноване судження про одночасну ініціацію. `PunchBackoff` здійснює експоненційний відступ за кількістю збоїв, `PunchBlacklist` тимчасово блокує протилежну сторону після послідовних збоїв, `SymPunchLock` гарантує, що одночасно виконується лише одне важке симетричне пробивання.

### Вбудовані стратегії

- `ConePuncher`: після обміну кандидатами адрес надсилає зондування в обох напрямках, призначений для конусного NAT.
- `SymPuncher`: `sym_to_cone()` для конусу проти симетричного, `both_easy_sym()` для обох передбачуваних симетричних; всередині використовує `PortSpray` для розсипу поруч із передбаченими портами.
- `TcpPuncher`: повторно використовує той самий локальний порт для TCP-одночасного відкриття та верифікації з'єднання.

Усі вони реалізують `PunchStrategy`, надаючи `method`, `signal_range`, `initiate` та `respond`, і викликаються `PunchCoordinator`.

### `PunchHost` та `PunchSignal`

`PunchHost` абстрагує ввід-вивід та годинник: розподіл/звільнення буферів, прив'язка UDP, прив'язка пулу портів, TCP-одночасне відкриття, сляп, поточний час, рефлексивна адреса та встановлення TTL. Реальні реалізації див. `HioPunchHost` та `ObfsPunchHost` у `mpath-hio`, імітаційна реалізація див. `SimPunchHost`.

`PunchSignal` вимагає лише надсилання та отримання `ControlMsg`. `CtlPunchSignal` може адаптувати будь-який `mpath_ctl::ControlChannel` у канал сигналізації.

### Суміжні crate

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): типи NAT та кроки.
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl): контрольні повідомлення та канали сигналізації.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): абстракції зв'язку та адрес.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio): реальний сокетовий хост.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): детермінований хост і симуляція NAT.
