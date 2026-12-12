# Координација за пробивање на NAT независна од runtime

`mpath-punch` е задолжен за поврзување на двете патеки по NAT: размена на типови на NAT и кандидатски адреси меѓу двете страни, избор на директна, конусна, симетрична или релациона стратегија, и предавање на врската што директно може да се користи во сесијата по успешното тестирање; кога UDP не е достапен, може да се користи и симултано TCP отворање.

crate-от сам не допира soketi и часовници; сите I/O оди преку `PunchHost`, а сите сигнали се внесуваат преку `PunchSignal`, па истата стратегија може да се извршува и во реалниот `hio` runtime преку [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) и во детерминистичкиот симулатор [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim).

## Употреба и интерфејс

```rust
//! Демонстрација на избор на стратегија за пробивање според NAT-типот на двете страни и проверка на тестирачките пораки за пробивање.

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // Конусен NAT кон предвидлив симетричен NAT: се користи предвидување на портата на симетричната страна
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // Тестирачкиот пакет е фиксен на 32 бајта, со magic и CRC32 проверка
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // Противникот одговара со Pong користејќи го сопствениот nonce
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

Целосниот код е достапен на [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs).

### Избор на стратегија

`select_punch_method(local, remote)` ги собира `NatType` на двете страни во `UdpNatClass` (`Open`, `Cone`, `EasySym`, `HardSym`, `Unknown`), а потоа преку табелата за одлучување го добива `PunchMethod`:

- `Direct`: двете страни се на јавната мрежа, директно поврзување.
- `Cone`: една од страните е отворена или двете се конусни.
- `SymToCone`: комбинација конусен и симетричен.
- `BothEasySym`: двете страни имаат симетричен NAT со предвидлив чекор.
- `TcpSimOpen`: повикувачот го избира `TcpPuncher` кога UDP-патот не е достапен; табелата за одлучување не го враќа овој метод.
- `RelayOnly`: една од страните е непозната или тешко симетрична, може да се користи само релеј.

### `PunchProfile` и кандидатски адреси

`PunchProfile` носи `nat`, предвидлив чекор `stride`, `nonce` за решавање судири, и најмногу `MAX_CANDIDATE_CNT` елементи од типот `Candidate`. `Candidate` се состои од `LinkAddr`, приоритет и дали е рефлексирана адреса. Имплементира `Encode` / `Decode` и може директно да се вклучи во корисниот товар на контролното соопштение.

### `PunchPacket`

Фиксен 32-бајтен пакет за тестирање; по magic и верзијата следат `kind` (`Ping` / `Pong`), `flag`, `session_token`, `sender_nonce`, `seq`, а последните 4 бајти се CRC32.

- `ping(session_token, sender_nonce, seq)` генерира пакет за тестирање.
- `pong(local_nonce)` генерира одговор.
- `encode_to(buf)` пишува и ја враќа должината.
- `decode_verify(pkt)` ја проверува должината, magic, верзијата и CRC32.

### `PunchCoordinator`

Целосен тек за координирање на една постапка за пробивање:

- `negotiate(signal, local, req_id)` разменува `PunchProfile`, ја утврдува `GlareRole` според вредноста на `nonce` и враќа профил на далечната страна, избраниот метод и улогата.
- `run_strategy(peer_key, role, ctx, strategy)` ја извршува стратегијата под заштита на задоцнување, црна листа и мутекс за симетрично пробивање, и враќа `Vec<PunchedPath>`.

`resolve_glare` е детерминистичка постапка за истовремено решавање судир. `PunchBackoff` експоненцијално задоцнува според бројот на неуспеси, `PunchBlacklist` привремено го блокира спротивникот по серија неуспеси, а `SymPunchLock` гарантира дека во секој момент се извршува само едно тешко симетрично пробивање.

### Вградени стратегии

- `ConePuncher`: по разменувањето кандидатски адреси испраќа пакети за тестирање во двете насоки, погоден за конусен NAT.
- `SymPuncher`: `sym_to_cone()` се користи за конусен наспроти симетричен, `both_easy_sym()` за двете страни со предвидлив симетричен; внатрешно користи `PortSpray` за испорака околу предвидените порти.
- `TcpPuncher`: го користи истиот локален порт за истовремено отворање на TCP врски и нивно потврдување.

Сите ги имплементираат `PunchStrategy` и нудат `method`, `signal_range`, `initiate` и `respond`, кои ги повикува `PunchCoordinator`.

### `PunchHost` и `PunchSignal`

`PunchHost` ги апстрахира влез/излез и часовникот: доделување/ослободување бафери, врзување UDP, врзување пул порти, истовремено отворање на TCP, спие, тековно време, рефлексиран адреси и поставување TTL. Реални имплементации се `HioPunchHost` и `ObfsPunchHost` во `mpath-hio`, симулирана имплементација е `SimPunchHost`.

`PunchSignal` бара само испраќање и примање на `ControlMsg`. `CtlPunchSignal` може да го адаптира било кој `mpath_ctl::ControlChannel` во канал за сигнализирање.

### Поврзани crate-и

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): типови на NAT и чекори.
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl): контролни соопштенија и канали за сигнализирање.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): апстракции за врски и адреси.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：Вистински socket домаќин.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim)：Детерминистички домаќин и симулација на NAT.
