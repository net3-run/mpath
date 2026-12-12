# Comhordú punch NAT nach mbraitheann ar an am rite

Is é `mpath-punch` atá freagrach as dhá shnáithe a oscailt tar éis NAT: malartóidh sé cineálacha NAT agus seoltaí iarrthacha an dá thaobh, roghnóidh sé beartas nasc díreach, coinigh, siméadrach nó idirghabhála, agus tar éirí do thástáil, tabharfaidh sé an nasc is féidir a sheoladh go díreach chuig an seisiún; nuair nach bhfuil UDP ar fáil, féadfar TCP a úsáid chun an nasc a oscailt ag an am céanna.

Ní dhéanann an crate aon idirghabháil le socket ná le clog; déantar gach I/O trí `PunchHost` agus cuirtear gach comharthaíocht isteach trí `PunchSignal`. Dá bhrí sin, féadfar an beartas céanna a rith ar [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) faoi rith `hio` fíor, nó ar an ionadaí cinntitheach [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim).

## Úsáid agus comhéadan

```rust
//! Léiríonn sé seo roghnú beartas punch de réir chineálacha NAT an dá thaobh, agus fíorú ar phacáistí tástála punch.

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // Úsáideann NAT coinigh tuar phort an taobh shiméadraigh le haghaidh NAT shiméadrach ríofa.
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // Tá pacáistí tástála 32 bait go daingean, agus tá magic agus deimhniú CRC32 iontu.
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // Freagraíonn an taobh eile le Pong ina nonce féin.
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

Féach [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs) don chód iomlán.

### Roghnú beartais

`select_punch_method(local, remote)` lúbadh `NatType` an dá thaobh ina `UdpNatClass` (`Open`, `Cone`, `EasySym`, `HardSym`, `Unknown`), ansin cuardach ar an tábla cinnteoireachta chun `PunchMethod` a fháil:

- `Direct`: tá an dá thaobh ar an ngréasán poiblí, ceanglaítear go díreach.
- `Cone`: tá taobh amháin oscailte nó tá an dá thaobh ina gcon.
- `SymToCone`: comhcheangal con agus siméadrach.
- `BothEasySym`: NATanna siméadracha le céim infheicthe ag an dá thaobh.
- `TcpSimOpen`: roghnaíonn an glaoiteoir `TcpPuncher` ar leith nuair nach bhfuil bealach UDP ar fáil; ní thabharfaidh an tábla cinnteoireachta é ar ais.
- `RelayOnly`: má tá taobh anaithniente nó siméadrach docht, níl ach reilsi ar féil.

### `PunchProfile` agus seoltaí iarrthacha

Iompraíonn `PunchProfile` `nat`, an chéim infheicthe `stride`, `nonce` chun coinbhleachtaí a réiteach, agus suas le `MAX_CANDIDATE_CNT` `Candidate`. Is `LinkAddr`, tosaíocht agus an seoladh frithchaiteach nó nach ea a bhíonn i `Candidate`. Cuireann `Encode` / `Decode` ar chumas é a chur go díreach i bpéireachas na teachtaireachta rialaithe.

### `PunchPacket`

Pacáiste brathaidh seasta 32 bhaitéar; tar éis an magic agus an leagain, tagann `kind` (`Ping` / `Pong`), `flag`, `session_token`, `sender_nonce`, `seq` as a chéile, agus is CRC32 iad na 4 bhaitéar deirneacha.

- `ping(session_token, sender_nonce, seq)` gineann brathadh.
- `pong(local_nonce)` gineann freagra.
- `encode_to(buf)` scríobhann agus thugann an fad ar ais.
- `decode_verify(pkt)` seiceálann an fad, an magic, an leagan agus CRC32.

### `PunchCoordinator`

Próiseas iomlán chun druil a chomhordú:

- `negotiate(signal, local, req_id)` malartaíonn `PunchProfile`, faigheann `GlareRole` de réir mhéid an `nonce`, agus thugann sé ar ais próifíl an taobh i bhfad, an modh roghnaithe agus an ról.
- `run_strategy(peer_key, role, ctx, strategy)` feidhmíonn an straitéis faoi chosaint na frithchúitimh, na liosta dubha agus an gcló mheitiúil an drúil shiméadrach, agus thugann sé `Vec<PunchedPath>` ar ais.

Is cinnteach `resolve_glare` réiteach a dhéanamh nuair a thosaíonn an dá thaobh ag an am céanna. Déanann `PunchBackoff` frithchúiteas easpónantúil de réir líon na dteip; cuireann `PunchBlacklist` cosc sealadach ar an gcomhghleac tar éis teip leanúnach; agus cinntíonn `SymPunchLock` nach bhfeidhmíonn ach druil throm shiméadrach amháin ag an am ar bith.

### Straitéisí ionsuite

- `ConePuncher`: tar éis seoltaí iarrthacha a mhalartú, seolann sé brathaidh go dá threo; oiriúnach do NATanna con.
- `SymPuncher`: úsáidtear `sym_to_cone()` le haghaidh con in aghaidh shiméadrach, agus `both_easy_sym()` le haghaidh siméadracht infheicthe ag an dá thaobh; úsáideann sé `PortSpray` istigh chun spraeáil a dhéanamh timpeall ar na portanna infheicthe.
- `TcpPuncher`: athúsáideann sé an port áitiúil céanna chun TCP a oscailt ag an am céanna agus chun an nasc a fhíorú.

Cuireann siad go léir `PunchStrategy` i bhfeidhm, tugann siad `method`, `signal_range`, `initiate` agus `respond` ar fáil, agus glaoitear orthu ó `PunchCoordinator`.

### `PunchHost` agus `PunchSignal`

Abhstraigeann `PunchHost` I/O agus clog: comhthreomhóirí a shannadh/aisghabháil, UDP a cheangal, carn portanna a cheangal, TCP a oscailt ag an am céanna, codladh, an t-am reatha, seoltaí frithchaiteacha agus socruithe TTL. Feictear cur i bhfeidhm fíor in `HioPunchHost` agus `ObfsPunchHost` de `mpath-hio`, agus cur i bhfeidhm insamhlaithe in `SimPunchHost`.

Ní éilíonn `PunchSignal` ach `ControlMsg` a sheoladh agus a fhaighinn. Is féidir le `CtlPunchSignal` aon `mpath_ctl::ControlChannel` a oiriúnú mar chainéal comharthaíochta.

### Crateanna gaolmhara

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): cineálacha NAT agus céimeanna.
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl): teachtaireachtaí rialaithe agus cainéil comharthaíochta.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): abstrachtacha nasc agus seoltaí.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：óstach socket fíor.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim)：óstach cinnteach agus simú NAT.
