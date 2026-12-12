# Эш вакытыннан бәйсез NAT-тишүне координацияләү

`mpath-punch` NAT артындагы ике юлны тоташтыру өчен җаваплы: ике якның NAT төрләрен һәм кандидат адресларын алмаштыра, туры тоташу, конус, симметрияле яки ретрансляция стратегиясен сайлый, ә сынау уңышлы булгач, сеанска турыдан-туры тапшырырга була торган канал бирә; UDP мөмкин булмаганда, TCP аша берьюлы ачуны да кулланырга мөмкин.

crate үзе socket һәм сәгатькә кагылмый: барлык I/O `PunchHost` аша, барлык сигналлар `PunchSignal` аша кертелә, шуңа күрә бер үк стратегияләр җыелмасы чын `hio` мохитендә эшләүче [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) өстендә дә, детерминистик симулятор [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim) эчендә дә эшли ала.

## Куллану һәм интерфейслар

```rust
//! Ике якның NAT төрләренә карап тишү стратегиясен сайлауны һәм тишү сынау хәбәрләрен тикшерүне күрсәтә.

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // Конуслы NAT алдан фаразлап була торган симметрияле NAT белән эшләгәндә симметрияле якның портын фаразлау кулланыла
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // Сынау пакетының күләме төгәл 32 байт, анда magic һәм CRC32 тикшерүе бар
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // Каршы як үзенең nonce кыйммәте белән Pong җавабын кайтара
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

Тулы кодны [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs) файлында карагыз.

### Стратегия сайлау

`select_punch_method(local, remote)` ике якның `NatType` кыйммәтләрен `UdpNatClass`ка (`Open`, `Cone`, `EasySym`, `HardSym`, `Unknown`) җыйнаклый, аннары карарлар таблицасыннан `PunchMethod` таба:

- `Direct`: ике як та ачык челтәрдә, турыдан-туры тоташа.
- `Cone`: якларның берсе ачык яки икесе дә конуслы.
- `SymToCone`: конуслы һәм симметрияле NAT комбинациясе.
- `BothEasySym`: ике як та адымы алдан фаразлап була торган симметрияле NAT.
- `TcpSimOpen`: UDP юлы мөмкин булмаганда чакыручы як `TcpPuncher`ны аерым сайлый; карарлар таблицасы аны кайтармый.
- `RelayOnly`: якларның берсе билгесез яки катгый симметрияле булганда, ретрансляция генә кулланыла.

### `PunchProfile` һәм кандидат адреслар

`PunchProfile` эчендә `nat`, фараз адымы `stride`, бәхәсне хәл итү өчен `nonce`, һәм иң күбе `MAX_CANDIDATE_CNT` сандагы `Candidate` була. `Candidate` `LinkAddr`, өстенлек дәрәҗәсе һәм аның рефлексив адрес булу-булмавыннан тора. `Encode` / `Decode` интерфейсларын гамәлгә ашыра, аны контроль хәбәр йөкләнешенә турыдан-туры куярга мөмкин.

### `PunchPacket`

Күләме төгәл 32 байт булган сынау пакетында magic һәм версиядән соң чиратлап `kind` (`Ping` / `Pong`), `flag`, `session_token`, `sender_nonce`, `seq` килә, ахыргы 4 байт CRC32 булып тора.

- `ping(session_token, sender_nonce, seq)` сынау хәбәрен булдыра.
- `pong(local_nonce)` җавап хәбәрен булдыра.
- `encode_to(buf)` буферга яза һәм озынлыкны кайтара.
- `decode_verify(pkt)` озынлыкны, magic, версияне һәм CRC32ны тикшерә.

### `PunchCoordinator`

Бер тапкыр NAT-тишүне координацияләүнең тулы барышы:

- `negotiate(signal, local, req_id)` `PunchProfile`ларны алмаштыра, `nonce` зурлыгы буенча `GlareRole` билгели һәм ерак якның profileын, сайланган методны һәм рольне кайтара.
- `run_strategy(peer_key, role, ctx, strategy)` стратегияне кире чигенү, кара исемлек һәм симметрияле тишүнең үзара искәрмә (mutex) яклавы астында башкара һәм `Vec<PunchedPath>` кайтара.

`resolve_glare` берьюлы башлау бәхәсен детерминистик рәвештә хәл итә. `PunchBackoff` уңышсызлыклар санына карап экспоненциаль рәвештә кире чигенә, `PunchBlacklist` эзлекле уңышсызлыклардан соң каршы якны вакытлыча тыя, ә `SymPunchLock` бер үк вакытта бер генә авыр симметрияле тишү башкарылуын тәэмин итә.

### Эчке стратегияләр

- `ConePuncher`: кандидат адресларны алмаштырганнан соң ике якка да сынау хәбәрләре җибәрә, конуслы NAT өчен кулланыла.
- `SymPuncher`: `sym_to_cone()` конуслы NAT симметриялегә каршы булганда, `both_easy_sym()` ике як та алдан фаразлап була торган симметрияле булганда кулланыла; эчендә фаразланган порт тирәсендә `PortSpray` ярдәмендә портлар таратыла.
- `TcpPuncher`: бер үк җирле портны яңадан кулланып, TCP аша берьюлы ача һәм тоташуны тикшерә.

Аларның барысы да `PunchStrategy` интерфейсын гамәлгә ашыра, `method`, `signal_range`, `initiate` һәм `respond` тәкъдим итә; аларны `PunchCoordinator` чакыра.

### `PunchHost` һәм `PunchSignal`

`PunchHost` I/O һәм сәгатьне абстракцияли: буферларны бүлеп бирү/кайтару, UDP бәйләү, портлар пулын бәйләү, TCP аша берьюлы ачу, йоклау, хәзерге вакыт, рефлексив адрес һәм TTL көйләүләре. Чын гамәлгә ашырулар `mpath-hio` проектындагы `HioPunchHost` һәм `ObfsPunchHost`та, ә симуляция гамәлгә ашыруы `SimPunchHost`та күрсәтелгән.

`PunchSignal` фәкать `ControlMsg` җибәрүне һәм кабул итүне таләп итә. `CtlPunchSignal` теләсә нинди `mpath_ctl::ControlChannel`ны сигналлау каналына яраклаштыра ала.

### Бәйле crateлар

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): NAT төрләре һәм адымнар.
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl): контроль хәбәрләр һәм сигналлау каналлары.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): каналлар һәм адреслар абстракцияләре.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：чын socket хосты.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim)：детерминант хост һәм NAT симуляциясе.
