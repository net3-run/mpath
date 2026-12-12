# Иштөө убактысына байланышпаган NAT ашуу координациясы

`mpath-punch` NAT артында эки жолду ачууга жооптуу: эки тараптын NAT түрлөрү менен талапкер дареги алмашылып, түз байланыш, конустук, симметриялуу же ретрансляция стратегиясы тандалат; текшерүү ийгиликтүү болгондон кийин сессияга түз бериле турган канал тапшырылат; UDP колдонууга болбой калганда, анын ордуна TCP аркылуу да бир убакта ачууга болот.

crate өзү socket менен убакыт саатына тийбейт: бардык I/O `PunchHost` аркылуу, ал эми бардык сигналдар `PunchSignal` аркылуу берилет. Ошондуктан бирдей стратегияны чыныгы `hio` иштөө чөйрөсүндөгү [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) долбоорунда да, детерминисттик симулятордогу [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim) долбоорунда да иштетүүгө болот.

## Колдонуу жана интерфейс

```rust
//! Демонстрацияда эки тараптын NAT түрүнө жараша ашуу стратегиясы тандалып, ашууну текшерүүчү билдирүүлөр текшерилет.

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // Конустук NAT болжолдоого мүмкүн болгон симметриялуу NAT үчүн симметриялуу тараптын портун болжолдоону колдонот
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // Текшерүү пакетинин өлчөмү так 32 байт, анда magic жана CRC32 текшерүүсү бар
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // Каршы тарап өзүнүн nonce мааниси менен Pong жообун кайтарат
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

Толук кодду [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs) файлынан караңыз.

### Стратегияны тандоо

`select_punch_method(local, remote)` эки тараптын `NatType` маанисин `UdpNatClass` (`Open`、`Cone`、`EasySym`、`HardSym`、`Unknown`) түрүнө жыйнап, чечимдер таблицасынан `PunchMethod` аныктайт：

- `Direct`：эки тарап теги жамааттык тармакта болсо, түз байланыш.
- `Cone`：бир тарап ачык болсо же эки тарап теги конустук болсо.
- `SymToCone`：конустук жана симметриялуу айкалышы.
- `BothEasySym`：эки тарап теги болжолдоого мүмкүн кадамдуу симметриялуу NAT.
- `TcpSimOpen`: UDP жолу жеткиликтүү болбогондо, чакыруучу тарап `TcpPuncher`ди өзүнчө тандайт; чечимдер таблицасы аны кайтарбайт.
- `RelayOnly`: Тараптардын кайсынысы да белгисиз же катуу симметриялуу болсо, ретрансляция аркылуу гана иштөөгө болот.

### `PunchProfile` жана кандидат дареги

`PunchProfile` `nat`ти, болжолдоо кадамы `stride`ди, кагылышууларды чечүү үчүн колдонулган `nonce`ди, ошондой эле эң көп дегенде `MAX_CANDIDATE_CNT` санындагы `Candidate` объектисин алып жүрөт. `Candidate` `LinkAddr`ден, артыкчылык деңгээлинен жана чагылдырылган дареги экенинен турат. `Encode` / `Decode` ишке ашырылып, аны түз эле башкаруу билдирүүсүнүн жүгүнө киргизүүгө болот.

### `PunchPacket`

Өлчөмү 32 байтка туруктуу текшерүү пакетынде magic жана версиядан кийин кезек менен `kind`（`Ping` / `Pong`）、`flag`、`session_token`、`sender_nonce`、`seq` келет; акыркы 4 байт CRC32 болуп саналат.

- `ping(session_token, sender_nonce, seq)` зонд (probe) түзөт.
- `pong(local_nonce)` жооп түзөт.
- `encode_to(buf)` жазат жана узундугун кайтарат.
- `decode_verify(pkt)` узундугун, magic, версиясын жана CRC32 текшерет.

### `PunchCoordinator`

Бир жолу тешик ачууну (hole punching) координациялоонун толук процесси:

- `negotiate(signal, local, req_id)` `PunchProfile` алмаштырат, `nonce` өлчөмү боюнча `GlareRole` аныктайт жана алыскы profile, тандалган ыкма менен ролду кайтарат.
- `run_strategy(peer_key, role, ctx, strategy)` чегинүү, кара тизме жана симметриялык тешип өтүү мьютексинин коргоосунда стратегияны аткарат, `Vec<PunchedPath>` кайтарат.

`resolve_glare` бир убакта демилгелөөнү детерминисттик түрдө чечет. `PunchBackoff` ийгиликсиздиктердин саны боюнча экспоненциалдык чегинүүнү аткарат, `PunchBlacklist` удаама-удаа ийгиликсиздиктен кийин каршы тарапты убактылуу блоктойт, `SymPunchLock` бир убакта бир гана оор симметриялык тешип өтүүнүн иштешин кепилдейт.

### Курулган стратегиялар

- `ConePuncher`：талапкер даректерди алмашкандан кийин эки багытта тең зонд жөнөтөт, конус түрүндөгү NAT үчүн ылайыктуу.
- `SymPuncher`: `sym_to_cone()` конус жана симметриялык жуп үчүн, `both_easy_sym()` эки тарап тең алдын ала болжолдонуучу симметрия үчүн; ичинде `PortSpray` болжолдонгон порттун айланасына чачуу үчүн колдонулат.
- `TcpPuncher`: ошол эле жергиликтүү портту кайра колдонуп, TCP бир убакта ачат жана байланышты текшерет.

Алардын баары `PunchStrategy` интерфейсин ишке ашырат, `method`, `signal_range`, `initiate` жана `respond` ыкмаларын сунуштайт, аларды `PunchCoordinator` чакырат.

### `PunchHost` жана `PunchSignal`

`PunchHost` I/O жана саатты абстракциялайт: буферлерди бөлүштүрүү/кайтарып алуу, UDP байлоо, порт пулун байлоо, TCP бир убакта ачуу, уктатуу, учурдагы убакыт, чагылдырылган дарек жана TTL жөндөөлөрү. Реалдуу ишке ашырылышы үчүн `mpath-hio` ичиндеги `HioPunchHost` жана `ObfsPunchHost`; симуляциялык ишке ашырылышы үчүн `SimPunchHost` караңыз.

`PunchSignal` `ControlMsg` жөнөтүүнү жана кабыл алууну гана талап кылат. `CtlPunchSignal` каалаган `mpath_ctl::ControlChannel`ды сигналдык каналга ылайыкташтыра алат.

### Байланыштуу crate

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat)：NAT түрү жана кадам.
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl)：Башкаруу билдирүүлөрү жана сигналдык канал.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：Байланыш линиясы жана дарек абстракциясы.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：Чыныгы socket хосту。
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim)：Детерминисттик хост жана NAT симуляциясы。
