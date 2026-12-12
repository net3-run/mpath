# Танзими NAT traversal, ки ба вақти иҷро вобаста нест

`mpath-punch` пас аз гузаштан аз NAT масъули кушодани ду роҳ аст: навъи NAT ва суроғаҳои номзадро аз ҳар ду ҷониб мубодила мекунад, стратегияи пайвастагии мустақим, конусӣ, симметрӣ ё ретранслятсиониро интихоб мекунад ва пас аз муваффақ шудани санҷиш пайвастагии мустақиман барои сеанс дастрасшавандаро пешниҳод мекунад; ҳангоми дастрас набудани UDP метавонад ҳамзамон TCP-ро низ кушад.

Худи crate ба socket ва соат даст намезанад: тамоми I/O тавассути `PunchHost` ва тамоми сигналгузорӣ тавассути `PunchSignal` ворид карда мешавад. Аз ин рӯ, ҳамин стратегия ҳам дар вақти иҷрои воқеии `hio` дар [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) ва ҳам дар симулятори детерминативии [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim) иҷро шуда метавонад.

## Истифода ва интерфейс

```rust
//! Намунаи интихоби стратегияи NAT traversal мутобиқи навъи NAT-и ҳар ду ҷониб ва санҷиши паёмҳои санҷишии traversal.

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // Барои NAT-и конусӣ нисбат ба NAT-и симметрии пешгӯишаванда пешгӯии порти ҷониби симметрӣ истифода мешавад
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // Паёми санҷишӣ доиман 32 байт буда, magic ва санҷиши CRC32 дорад
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // Ҷониби муқобил бо nonce-и худ ба Pong ҷавоб медиҳад
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

Коди пурра дар [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs) ҷойгир аст.

### Интихоби стратегия

`select_punch_method(local, remote)` `NatType`-и ҳар ду ҷонибро ба `UdpNatClass` (`Open`, `Cone`, `EasySym`, `HardSym`, `Unknown`) табдил медиҳад ва сипас тавассути ҷадвали қарор `PunchMethod`-ро меёбад:

- `Direct`: ҳар ду ҷониб дар шабакаи ошкоро қарор доранд ва мустақим пайваст мешаванд.
- `Cone`: яке аз ҷонибҳо ошкоро ё ҳар ду ҷониб конусӣ мебошанд.
- `SymToCone`: таркиби конусӣ ва симметрӣ.
- `BothEasySym`: ҳар ду ҷониб NAT-и симметрии дорои қадами пешгӯишаванда доранд.
- `TcpSimOpen`: ҳангоми дастрас набудани роҳи UDP ҷониби даъваткунанда алоҳида `TcpPuncher`-ро интихоб мекунад; ҷадвали қарор онро барнамегардонад.
- `RelayOnly`: агар яке аз ҷонибҳо номаълум ё симметрии сахт бошад, танҳо ретранслятсия имконпазир аст.

### `PunchProfile` ва суроғаҳои номзад

`PunchProfile` дорои `nat`, қадами пешгӯӣ `stride`, `nonce` барои ҳалли ихтилоф ва на бештар аз `MAX_CANDIDATE_CNT` адад `Candidate` мебошад. `Candidate` аз `LinkAddr`, дараҷаи афзалият ва нишонаи ин ки суроға рефлективӣ аст ё не, таркиб ёфтааст. Он `Encode` / `Decode`-ро амалӣ карда, мустақиман ба бори паёми идоракунӣ ҷойгир карда мешавад.

### `PunchPacket`

Паёми санҷишии доимии 32-байта пас аз magic ва версия ба тартиб `kind` (`Ping` / `Pong`), `flag`, `session_token`, `sender_nonce` ва `seq`-ро дар бар мегирад; 4 байти охирин CRC32 мебошанд.

- `ping(session_token, sender_nonce, seq)` паёми санҷиширо тавлид мекунад.
- `pong(local_nonce)` ҷавобро тавлид мекунад.
- `encode_to(buf)` маълумотро менависад ва дарозиро бармегардонад.
- `decode_verify(pkt)` дарозӣ, magic, версия ва CRC32-ро санҷида мекунад.

### `PunchCoordinator`

Раванди пурраи як бор танзими NAT traversal:

- `negotiate(signal, local, req_id)` `PunchProfile`-ҳоро мубодила мекунад, мутобиқи қимати `nonce` `GlareRole`-ро муайян карда, profile-и ҷониби дур, усули интихобшуда ва нақшро бармегардонад.
- `run_strategy(peer_key, role, ctx, strategy)` стратегияро таҳти ҳифзи таъхири пас аз нокомӣ, рӯйхати сиёҳ ва қулфи мутақобилнамоии NAT traversal-и симметрӣ иҷро карда, `Vec<PunchedPath>`-ро бармегардонад.

`resolve_glare` тасмимгирии детерминативии ҳамзамонро оғоз мекунад. `PunchBackoff` мутобиқи шумораи нокомӣ таъхири экспоненсиалӣ татбиқ мекунад, `PunchBlacklist` пас аз нокомии пайдарпай ҷониби муқобилро муваққатан маҳдуд мекунад ва `SymPunchLock` кафолат медиҳад, ки дар як вақт танҳо як NAT traversal-и симметрии вазнин иҷро шавад.

### Стратегияҳои сохташуда

- `ConePuncher`: пас аз мубодилаи суроғаҳои номзад аз ҳар ду самт паёмҳои санҷишӣ мефиристад ва барои NAT-и конусӣ мувофиқ аст.
- `SymPuncher`: `sym_to_cone()` барои мавриди конусӣ нисбат ба симметрӣ ва `both_easy_sym()` барои ҳар ду ҷониби дорои NAT-и симметрии пешгӯишаванда истифода мешавад; дар дохил `PortSpray`-ро барои фиристодани паём ба портҳои наздики пешгӯишуда истифода мебарад.
- `TcpPuncher`: як порти маҳаллиро барои кушодани ҳамзамони TCP истифода бурда, пайвастшавиро тасдиқ мекунад.

Ҳамаи онҳо `PunchStrategy`-ро амалӣ карда, `method`, `signal_range`, `initiate` ва `respond`-ро пешниҳод мекунанд ва аз ҷониби `PunchCoordinator` даъват мешаванд.

### `PunchHost` ва `PunchSignal`

`PunchHost` I/O ва соатро абстрактӣ мекунад: тақсим ва барқарор кардани буферҳо, пайваст кардани UDP, пайваст кардани маҷмӯаи портҳо, кушодани ҳамзамони TCP, хобидан, вақти кунунӣ, суроғаҳои рефлективӣ ва танзими TTL. Амалияҳои воқеӣ дар `HioPunchHost` ва `ObfsPunchHost`-и `mpath-hio` ва амалияи симулятсионӣ дар `SimPunchHost` ҷойгиранд.

`PunchSignal` танҳо фиристодан ва қабул кардани `ControlMsg`-ро талаб мекунад. `CtlPunchSignal` метавонад ҳар гуна `mpath_ctl::ControlChannel`-ро ба канали сигналгузорӣ мутобиқ созад.

### Crate-ҳои марбут

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): навъи NAT ва қадами пешгӯӣ.
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl): паёмҳои идоракунӣ ва каналҳои сигналгузорӣ.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): абстраксияҳои пайвастагӣ ва суроға.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：мизбони socket-и воқеӣ.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim)：мизбони детерминистӣ ва моделсозии NAT.
