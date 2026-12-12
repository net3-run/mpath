# Cydgysylltu punch NAT heb gysylltiad â'r amser rhedeg

Mae `mpath-punch` yn gyfrifol am

Nid yw'r crate ei hun yn cyffwrdd â soced na'r cloc; mae'r holl I/O yn mynd trwy `PunchHost`, a'r holl signalau'n cael eu chwistrellu trwy `PunchSignal`. Felly gall yr un polisi redeg ar [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio), sy'n defnyddio amgylchedd rhedeg `hio` go iawn, ac hefyd ar yr efelychydd pendant [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim).

## Defnydd a rhyngwyneb

```rust
//! Yn dangos sut i ddewis strategaeth tyllu yn ôl mathau NAT y ddwy ochr, ac yn gwirio'r pecynnau canfod tyllu.

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // Mae NAT conig yn defnyddio rhagfynegiad porth yr ochr gymesur ar gyfer NAT cymesur y gellir ei ragfynegi
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // Mae'r pecyn canfod yn sefydlog ar 32 beit, gyda magic a gwiriad CRC32
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // Mae'r ochr arall yn ateb Pong gyda'i nonce ei hun
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

Gweler y cod cyflawn yn [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs).

### Dewis polisi

Mae `select_punch_method(local, remote)` yn plygu `NatType` y ddwy ochr yn `UdpNatClass` (`Open`, `Cone`, `EasySym`, `HardSym`, `Unknown`), ac yna'n chwilio'r tabl penderfyniadau i gael `PunchMethod`:

- `Direct`: Mae'r ddwy ochr ar y rhwydwaith cyhoeddus, cysylltu'n uniongyrchol.
- `Cone`: Mae un ochr yn agored neu mae'r ddwy ochr yn gonig.
- `SymToCone`: Cyfuniad o gonig a chymesur.
- `BothEasySym`: Mae'r ddwy ochr yn NAT cymesur ag ymdrech ragfynegadwy.
- `TcpSimOpen`: Bydd y galwr yn dewis `TcpPuncher` ar wahân pan nad yw llwybr UDP ar gael; ni fydd y tabl penderfyniadau yn ei ddychwelyd.
- `RelayOnly`: Mae un ochr yn anhysbys neu'n gymesur caled, felly dim ond trwy relái y gellir mynd.

### `PunchProfile` a chyfeiriadau ymgeiswyr

Mae `PunchProfile` yn cario `nat`, y cam rhagfynegi `stride`, `nonce` ar gyfer datrys gwrthdaro, ac ar y mwyaf `MAX_CANDIDATE_CNT` o `Candidate`. Mae `Candidate` yn cynnwys `LinkAddr`, blaenoriaeth, ac a yw'n gyfeiriad adlewyrch. Mae'n gweithredu `Encode` / `Decode`, a gellir ei roi'n uniongyrchol ym mhayload neges reoli.

### `PunchPacket`

Pecyn canfod sefydlog o 32 beit; ar ôl magic a fersiwn daw `kind` (`Ping` / `Pong`), `flag`, `session_token`, `sender_nonce`, `seq` yn eu tro, gyda 4 beit o CRC32 ar y diwedd.

- Mae `ping(session_token, sender_nonce, seq)` yn cynhyrchu canfod.
- Mae `pong(local_nonce)` yn cynhyrchu ateb.
- Mae `encode_to(buf)` yn ysgrifennu ac yn dychwelyd y hyd.
- Mae `decode_verify(pkt)` yn gwirio'r hyd, magic, fersiwn a CRC32.

### `PunchCoordinator`

Y broses gyflawn ar gyfer cydgysylltu un tyllu:

- Mae `negotiate(signal, local, req_id)` yn cyfnewid `PunchProfile`, yn cael `GlareRole` yn ôl maint `nonce`, ac yn dychwelyd proffil yr ochr bell, y dull a ddewiswyd a'r rôl.
- Mae `run_strategy(peer_key, role, ctx, strategy)` yn gweithredu'r polisi dan amddiffyn y gwrthgefn, y rhestr ddu a'r clo cyd-gyfyngol ar gyfer tyllu cymesur, ac yn dychwelyd `Vec<PunchedPath>`.

Mae `resolve_glare` yn ddyfarniad pendant ar gyfer cychwyn ar yr un pryd. Mae `PunchBackoff` yn gwrthgefn yn esbonyddol yn ôl nifer y methiannau, mae `PunchBlacklist` yn gwahardd yr ochr arall dros dro ar ôl methiannau olynol, ac mae `SymPunchLock` yn sicrhau mai dim ond un tyllu cymesur trwm sy'n rhedeg ar unrhyw un adeg.

### Polisïau adeiledig

- `ConePuncher`: Ar ôl cyfnewid cyfeiriadau ymgeiswyr, anfon canfodion i'r ddau gyfeiriad; addas ar gyfer NAT conig.
- `SymPuncher`: Defnyddir `sym_to_cone()` ar gyfer conig yn erbyn cymesur, a `both_easy_sym()` ar gyfer y ddwy ochr gymesur y gellir eu rhagfynegi; yn fewnol, mae'n defnyddio `PortSpray` i chwistrellu o amgylch y porthoedd rhagfynegedig.
- `TcpPuncher`: Ailddefnyddio'r un porth lleol i wneud agoriad TCP ar yr un pryd a gwirio'r cysylltiad.

Maent i gyd yn gweithredu `PunchStrategy`, gan ddarparu `method`, `signal_range`, `initiate` a `respond`, a'u galw gan `PunchCoordinator`.

### `PunchHost` a `PunchSignal`

Mae `PunchHost` yn haniaethu I/O a'r cloc: dyrannu/ailgylchu byfferau, rhwymo UDP, rhwymo pwll porthoedd, agor TCP ar yr un pryd, cysgu, yr amser presennol, cyfeiriadau adlewyrch a gosodiadau TTL. Gweler `HioPunchHost` a `ObfsPunchHost` yn `mpath-hio` am y gweithrediad go iawn, a `SimPunchHost` am y gweithrediad efelychu.

Mae `PunchSignal` ond yn gofyn am anfon a derbyn `ControlMsg`. Gall `CtlPunchSignal` addasu unrhyw `mpath_ctl::ControlChannel` yn sianel signalau.

### Crate perthnasol

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): Mathau NAT a cham.
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl): Negeseuon rheoli a sianeli signalau.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): Haniaethau cysylltiad a chyfeiriad.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：Gwesteiwr soced go iawn.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim)：Gwesteiwr pendant a simuladur NAT.
