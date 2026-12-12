# Co-òrdanachadh punching NAT neo-eisimeileach bhon a' ruith

Tha `mpath-punch` a' freagairt air dà shlè do cheangal an taobh eile de NAT: eadar-ghluasad seòrsaichean NAT agus seòlaidhean tagraiche an dà thaobh, taghadh ro-innleachd ceangail dhìreach, coneach, co-chothromach no reul-chridhe, agus às dèidh sgrùdadh soirbheachail, lìon a lìbhrighe gu dìreach chun an t-suidheachaidh; nuair nach eil UDP rim faighinn, faodar TCP fhosgladh aig an aon àm cuideachd.

Chan eil an crate fhèin a' beantainn ri socket no clog; thèid a h-uile I/O tro `PunchHost` agus a h-uile comharra tro `PunchSignal` a chur a-steach, gus am bi an aon ro-innleachd a' ruith air [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) fo a' ruith `hio` fhìor, no air an t-simileadair cinnteach [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim).

## Cleachdadh agus eadar-aghaidh

```rust
//! Demo a' taghadh ro-innleachd punching a rèir seòrsaichean NAT an dà thaobh, agus a' dearbhadh pacaidean sgrùdaidh punching.

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // Airson NAT coneach an aghaidh NAT co-chothromach ro-innseach, cleachdar ro-innse port an taobh cho-chothromaich.
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // Tha pacaidean sgrùdaidh stèidhichte air 32 bait, le magic agus dearbhadh CRC32.
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // Freagraidh an taobh eile le Pong a' cleachdadh a nonce fhèin.
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

Faicear an còd iomlan ann an [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs).

### Taghadh ro-innleachd

`select_punch_method(local, remote)` a' lùbadh `NatType` an dà thaobh gu `UdpNatClass` (`Open`, `Cone`, `EasySym`, `HardSym`, `Unknown`), agus an uair sin a' coimhead air a' chlàr co-dhùnaidh airson `PunchMethod`:

- `Direct`: tha an dà thaobh air an lìonra phoblach, agus thèid an ceangal gu dìreach.
- `Cone`: tha aon taobh fosgailte, no tha an dà thaobh coneach.
- `SymToCone`: co-mheasgachadh de choneach agus co-chothromach.
- `BothEasySym`: tha an dà thaobh nan NAT co-chothromach le ceumannan ro-innseach.
- `TcpSimOpen`: taghaidh an neach-gairm `TcpPuncher` fa leth nuair nach eil slighe UDP rim faighinn; cha till an clàr co-dhùnaidh e.
- `RelayOnly`: tha aon taobh neo-aithnichte no cruaidh-cho-chothromach, agus chan urrainnear ach reul-chridhe a chleachdadh.

### `PunchProfile` agus seòlaidhean tagraiche

Tha `PunchProfile` a' giùlan `nat`, an ceum ro-innseach `stride`, `nonce` airson co-dhùnadh còmhstri, agus suas ri `MAX_CANDIDATE_CNT` `Candidate`. Tha `Candidate` air a dhèanamh suas de `LinkAddr`, prìomhachas, agus comharra air an e seòladh meòrachaidh a th' ann. Tha e a' cur an gnìomh `Encode` / `Decode`, agus faodar a chur gu dìreach ann am pàirt-luchdachaidh teachdaireachdan-smachd.

### `PunchPacket`

Tha paca sgrùdaidh stèidhichte air 32 bait; às dèidh magic agus an tionndaidh, tha `kind` (`Ping` / `Pong`), `flag`, `session_token`, `sender_nonce`, `seq` ann an òrdugh, agus tha 4 bhait CRC32 aig an deireadh.

- `ping(session_token, sender_nonce, seq)` a' cruthachadh sgrùdadh.
- `pong(local_nonce)` a' cruthachadh freagairt.
- `encode_to(buf)` a' sgrìobhadh agus a' tilleadh an fhaid.
- `decode_verify(pkt)` a' dearbhadh an fhaid, magic, an tionndaidh agus CRC32.

### `PunchCoordinator`

Pròiseas iomlan co-òrdanachaidh aon phuinge punching:

- `negotiate(signal, local, req_id)` a' malairt `PunchProfile`, a' faighinn `GlareRole` a rèir meud an `nonce`, agus a' tilleadh profile an taobh fhaodainn, an dòigh taghte agus an dreuchd.
- `run_strategy(peer_key, role, ctx, strategy)` a' ruith an ro-innleachd fo dhìon a' chùlaibh, a' chlàir-dhubh agus glas a-muigh punching co-chothromaich; a' tilleadh `Vec<PunchedPath>`.

`resolve_glare` a' co-dhùnadh aig an aon àm ann an dòigh chinnteach. Tha `PunchBackoff` a' dèanamh cùlaibh eas-umhail a rèir àireamh nan teipichean, tha `PunchBlacklist` a' bannachadh an taobh eile gu sealach às dèidh teipichean leantainneach, agus tha `SymPunchLock` a' dèanamh cinnteach nach ruith ach aon phuinge punching co-chothromach trom aig an aon àm.

### Ro-innleachdan togte

- `ConePuncher`: às dèidh seòlaidhean tagraiche a mhalairt, cuiridh e pacaidean sgrùdaidh san dà dhìreach; freagarrach do NAT coneach.
- `SymPuncher`: cleachdaidh e `sym_to_cone()` airson coneach an aghaidh co-chothromach, agus `both_easy_sym()` airson an dà thaobh co-chothromach le ceumannan ro-innseach; a-staigh, cleachdaidh e `PortSpray` airson portan a sprèadhadh timcheall air na portan ro-innseach.
- `TcpPuncher`: ath-chleachdaidh e an aon phort ionadail airson TCP fhosgladh aig an aon àm agus dearbhadh air a' cheangal.

Tha iad uile a' cur an gnìomh `PunchStrategy`, a' toirt seachad `method`, `signal_range`, `initiate` agus `respond`, agus thèid an gairm le `PunchCoordinator`.

### `PunchHost` agus `PunchSignal`

`PunchHost` a' gabhail I/O agus clog mar abstracht: allocation agus tilleadh bhufaran, ceangal UDP, ceangal pùl portan, fosgladh TCP aig an aon àm, cadal, an t-àm làithreach, seòlaidhean meòrachaidh agus suidheachadh TTL. Faicear na h-implementachaidhean fìor ann an `HioPunchHost` agus `ObfsPunchHost` ann an `mpath-hio`, agus an t-implementachadh samhlachail ann an `SimPunchHost`.

`PunchSignal` chan eil e ag iarraidh ach `ControlMsg` a chur agus a ghabhail. Faodaidh `CtlPunchSignal` `mpath_ctl::ControlChannel` sam bith a thionndadh gu sianal comharrachaidh.

### Cratean co-cheangailte

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): seòrsaichean NAT agus ceumannan.
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl): teachdaireachdan-smachd agus sianalan comharrachaidh.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): abstrachaidhean lìn agus seòlaidh.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio): Òstach socket fìor.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): Òstach dearbhach agus dàimh NAT.
