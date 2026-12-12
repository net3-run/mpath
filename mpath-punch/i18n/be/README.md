# Каардынацыя прабівання NAT, незалежная ад асяроддзя выканання

`mpath-punch` адказвае за прабіванне двух шляхоў праз NAT: абмен тыпамі NAT і кандыдатнымі адрасамі абодвух бакоў, выбар стратэгіі прамой сувязі, конусападобнага, сіметрычнага або рэлейнага злучэння і пасля паспяховага даследавання перадача каналу, які можна непасрэдна выкарыстоўваць у сеансе; калі UDP недаступны, можна перайсці на адначасовае адкрыццё TCP.

Крэйт сам не закранае сокетаў і гадзінніка: усе I/O ідуць праз `PunchHost`, уся сігналізацыя ін'ектуецца праз `PunchSignal`, таму адзін і той жа набор стратэгій можа працаваць як у рэальным рантайме `hio` — [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio), так і ў дэтэрмінаваным сімулятары [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim).

## Выкарыстанне і інтэрфейс

```rust
//! Дэманструе выбар стратэгіі прабівання па тыпах NAT абодвух бакоў і праверку пакетаў-запытаў прабівання.

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // Канічны NAT супраць прадказальнага сіметрычнага NAT выкарыстоўвае прадказанне порта з боку сіметрыі
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // Пакет запыту фіксаваны — 32 байты, з magic і праверкай CRC32
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // Пір адказвае Pong сваім nonce
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

Поўны код гл. у [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs).

### Выбар стратэгіі

`select_punch_method(local, remote)` згортвае `NatType` абодвух бакоў у `UdpNatClass` (`Open`, `Cone`, `EasySym`, `HardSym`, `Unknown`), затым па табліцы рашэнняў атрымлівае `PunchMethod`:

- `Direct`: абодва бакі ў публічнай сетцы — злучэнне напрамую.
- `Cone`: любы з бакоў адкрыты або абодва канічныя.
- `SymToCone`: камбінацыя канічнага і сіметрычнага.
- `BothEasySym`: абодва бакі — сіметрычныя NAT з прадказальным крокам.
- `TcpSimOpen`: выклікаючы бок асобна выбірае `TcpPuncher`, калі шлях праз UDP недаступны; табліца рашэнняў яго не вяртае.
- `RelayOnly`: любы з бакоў невядомы або жорстка сіметрычны — магчымы толькі рэлей.

### `PunchProfile` і адрасы-кандыдаты

`PunchProfile` змяшчае `nat`, крок прадказання `stride`, `nonce` для вырашэння канфліктаў, а таксама да `MAX_CANDIDATE_CNT` элементаў `Candidate`. `Candidate` складаецца з `LinkAddr`, прыярытэту і прыкметы, ці з'яўляецца адрас адлюстраваным. Рэалізуе `Encode` / `Decode`, можа непасрэдна змяшчацца ў карысную нагрузку кантрольнага паведамлення.

### `PunchPacket`

Фіксаваны 32-байтавы пакет запыту: пасля magic і версіі паслядоўна ідуць `kind` (`Ping` / `Pong`), `flag`, `session_token`, `sender_nonce`, `seq`, а апошнія 4 байты — CRC32.

- `ping(session_token, sender_nonce, seq)` стварае запыт.
- `pong(local_nonce)` стварае адказ.
- `encode_to(buf)` запісвае і вяртае даўжыню.
- `decode_verify(pkt)` правярае даўжыню, magic, версію і CRC32.

### `PunchCoordinator`

Поўны працэс каардынацыі аднаго прабівання:

- `negotiate(signal, local, req_id)` абменьваецца `PunchProfile`, па велічыні `nonce` вызначае `GlareRole` і вяртае профіль аддаленага боку, выбраны метад і ролю.
- `run_strategy(peer_key, role, ctx, strategy)` выконвае стратэгію пад абаронай адкладу, чорнага спісу і ўзаемавыключальніка сіметрычнага прабівання, вяртае `Vec<PunchedPath>`.

`resolve_glare` — гэта дэтэрмінаванае вырашэнне адначасовага ініцыявання. `PunchBackoff` робіць экспаненцыяльны адклад па колькасці няўдач, `PunchBlacklist` часова блакуе пір пасля паслядоўных няўдач, `SymPunchLock` гарантуе, што адначасова выконваецца толькі адно цяжкае сіметрычнае прабіванне.

### Убудаваныя стратэгіі

- `ConePuncher`: пасля абмену адрасамі-кандыдатамі двухбакова шле запыты, падыходзіць для канічнага NAT.
- `SymPuncher`: `sym_to_cone()` — для канічнага супраць сіметрычнага, `both_easy_sym()` — для абодвух прадказальных сіметрычных; унутры выкарыстоўвае `PortSpray` для распылення вакол прадказаных партоў.
- `TcpPuncher`: паўторна выкарыстоўвае той жа лакальны порт для адначасовага адкрыцця TCP і праверкі злучэння.

Усе яны рэалізуюць `PunchStrategy`, прадастаўляюць `method`, `signal_range`, `initiate` і `respond`, выклікаюцца з `PunchCoordinator`.

### `PunchHost` і `PunchSignal`

`PunchHost` абстрагуе I/O і гадзіннік: размеркаванне/вызваленне буфераў, прывязка UDP, прывязка пула партоў, адначасовае адкрыццё TCP, сон, бягучы час, адлюстраваны адрас і ўстаноўка TTL. Рэальныя рэалізацыі гл. у `HioPunchHost` і `ObfsPunchHost` з `mpath-hio`, мадэльная рэалізацыя — `SimPunchHost`.

`PunchSignal` патрабуе толькі адпраўкі і прыёму `ControlMsg`. `CtlPunchSignal` можа адаптаваць любы `mpath_ctl::ControlChannel` у канал сігналізацыі.

### Звязаныя крэйты

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): тыпы NAT і крок.
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl): кантрольныя паведамленні і канал сігналізацыі.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): абстракцыя канала і адраса.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio): рэальны socket-хост.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): адназначны хост і сімуляцыя NAT.
