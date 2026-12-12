# NAT-gögnunarsamhæfing sem er óháð keyrslutíma

`mpath-punch` sér um að opna tvær leiðir aftan á NAT: skiptist á NAT-gerðum og mögulegum netfangum beggja aðila, velur beint samband, keilulaga, samhverfa eða milligönguáætlun og afhendir, eftir að athugun hefur tekist, tengingu sem má beint afleifa í samspili; þegar UDP er óaðgengilegt má jafnframt nota samtímisopnun með TCP.

Sjálft crate snertir hvorki socket né klukku; allur I/O fer í gegnum `PunchHost` og öll stýrimerki eru innspruðað í gegnum `PunchSignal`. Því má keyra sömu áætlun bæði á raunverulegu `hio`-keyrsluumhverfi [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) og í ákveðinni hermun [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim).

## Notkun og viðmót

```rust
//! Sýnir hvernig velja má gögnunaráætlun út frá NAT-gerðum beggja aðila og staðfesta gögnunarathugunarpakka.

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // Keilulaga NAT notar portspá á samhverfu hliðinni þegar samhverfa NAT er fyrirframframkvæmanleg
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // Athugunarpakki er fastur 32 baítar og inniheldur magic og CRC32-staðfestingu
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // Andhverfur aðili svarar Pong með eigin nonce
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

Heildar kóðinn má finna í [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs).

### Val á áætlun

`select_punch_method(local, remote)` þjappar `NatType` beggja aðila niður í `UdpNatClass` (`Open`, `Cone`, `EasySym`, `HardSym`, `Unknown`) og leitar í ákvörðunartöflu til að fá `PunchMethod`:

- `Direct`: báðir aðilar eru á almennum neti og tengjast beint.
- `Cone`: annar aðilinn er opinn eða báðir eru keilulaga.
- `SymToCone`: samsetning keilulaga og samhverfs NAT.
- `BothEasySym`: báðir aðilar hafa samhverft NAT með fyrirframframkvæmanlegu skrefi.
- `TcpSimOpen`: kallandinn velur sjálfur `TcpPuncher` þegar UDP-leið er óaðgengileg; ákvörðunartalan skilar ekki þessu gildi.
- `RelayOnly`: annar aðilinn er óþekktur eða með harðsamhverft NAT, svo aðeins er hægt að nota milligöngu.

### `PunchProfile` og möguleg netfang

`PunchProfile` ber með sér `nat`, spáskrefið `stride`, `nonce` til að úrskurða ágreining og að hámarki `MAX_CANDIDATE_CNT` `Candidate`. `Candidate` samanstendur af `LinkAddr`, forgangi og því hvort netfangið sé endurspeglað. Útfærir `Encode` / `Decode` og má því setja beint í gögn stýrimerkis.

### `PunchPacket`

Fastur 32 baíta athugunarpakki: eftir magic og útgáfu fylgja í röð `kind` (`Ping` / `Pong`), `flag`, `session_token`, `sender_nonce`, `seq` og síðustu 4 baítarnir eru CRC32.

- `ping(session_token, sender_nonce, seq)` býr til athugunarpakka.
- `pong(local_nonce)` býr til svar.
- `encode_to(buf)` skrifar gögnin og skilar lengdinni.
- `decode_verify(pkt)` staðfestir lengd, magic, útgáfu og CRC32.

### `PunchCoordinator`

Heildarferlið við eina NAT-gögnun:

- `negotiate(signal, local, req_id)` skiptist á `PunchProfile`, ákvarðar `GlareRole` út frá stærð `nonce` og skilar profile fjarlægða aðilans, valinni aðferð og hlutverki.
- `run_strategy(peer_key, role, ctx, strategy)` framkvæmir áætlunina undir vernd veldislegs biðtímastýris, svartlista og samkeppnisláss fyrir samhverfa gögnun og skilar `Vec<PunchedPath>`.

`resolve_glare` framkvæmir ákveðinn samtímaágreiningsúrskurð. `PunchBackoff` eykur biðtímann veldislega eftir fjölda mistaka, `PunchBlacklist` bannar fjarlægða aðilann tímabundið eftir samfelld mistök og `SymPunchLock` tryggir að aðeins ein þung samhverf gögnun sé keyrð í einu.

### Innbyggðar áætlanir

- `ConePuncher`: skiptist á mögulegum netfangum og sendir athugunarpakka í báðar áttir; hentar keilulaga NAT.
- `SymPuncher`: `sym_to_cone()` er notað þegar keilulaga NAT hittir samhverft NAT og `both_easy_sym()` þegar báðir aðilar hafa fyrirframframkvæmanlegt samhverft NAT; innanhúss er `PortSpray` notað til að dreifa athugunum í nágrenni spáðra porta.
- `TcpPuncher`: endurnýtir sama staðbundna port til samtímis TCP-opunar og staðfestir tenginguna.

Þau útfæra öll `PunchStrategy` og bjóða `method`, `signal_range`, `initiate` og `respond`, sem `PunchCoordinator` kallar.

### `PunchHost` og `PunchSignal`

`PunchHost` fela I/O og klukku: úthluta og endurheimtir buffur, bindur UDP, bindur portasafn, samtímis TCP-opnun, svefn, núverandi tími, endurspeglað netfang og TTL-stillingar. Raunveruleg útfærsla er `HioPunchHost` og `ObfsPunchHost` í `mpath-hio`, en hermunarútfærsla er `SimPunchHost`.

`PunchSignal` krefst aðeins þess að senda og móta `ControlMsg`. `CtlPunchSignal` getur aðlagað hvaða `mpath_ctl::ControlChannel` sem er að stýrimerkjaferli.

### Tengd crate

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): NAT-gerðir og skref.
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl): stýrimerki og stýrimerkjaferli.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): abstraktúrar fyrir tengingar og netfang.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio): Raunverulegur socket-vertjónur.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): Ákveðin vertjónur og NAT-simulun.
