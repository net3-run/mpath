# Koordino de NAT-travertado sendependa de la funkciado

`mpath-punch` respondecas pri interkonektado de du vojoj post NAT: ĝi interŝanĝas la NAT-tipojn kaj kandidatajn adresojn de ambaŭ flankoj, elektas rekta, konusa, simetria aŭ relaja strategion, kaj post sukcesa sondado liveras ligon rekte al la sesio; kiam UDP ne disponeblas, ĝi ankaŭ povas samtempe malfermi TCP.

La crate mem ne tuŝas soketojn nek horloĝojn; ĉiuj en- kaj eligoj pasas per `PunchHost`, kaj ĉiuj signaloj estas enmetitaj per `PunchSignal`. Tial la sama strategio povas funkcii en la reala `hio`-funkciaro [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio), same kiel en la determinisma simulilo [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim).

## Uzo kaj interfaĉo

```rust
//! Ekzemplo pri elektado de traverta strategio laŭ la NAT-tipoj de ambaŭ flankoj kaj pri kontrolado de travertaj detektaj mesaĝoj.

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // Konusaj NAT-oj uzas antaŭdiron de la simetria flanko por antaŭvideblaj simetriaj NAT-oj.
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // Detektaj pakaĵoj havan fiksan longon de 32 bajtoj kaj enhavas magic-kodon kaj CRC32-kontrolon.
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // La alia flanko respondas per Pong kun sia propra nonce.
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

La kompleta kodo troviĝas ĉe [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs).

### Elektado de strategio

`select_punch_method(local, remote)` reduktas la `NatType`-ojn de ambaŭ flankoj al `UdpNatClass` (`Open`, `Cone`, `EasySym`, `HardSym`, `Unknown`), kaj poste serĉas en la decida tabelo por ricevi `PunchMethod`:

- `Direct`: ambaŭ flankoj estas sur la publika reto, do ili rekte konektiĝas.
- `Cone`: unu flanko estas malferma aŭ ambaŭ estas konusaj.
- `SymToCone`: kombino de konusa kaj simetria NAT-o.
- `BothEasySym`: ambaŭ flankoj havas simetriajn NAT-ojn kun antaŭvidebla paŝo.
- `TcpSimOpen`: la alvokanto aparte elektas `TcpPuncher` kiam la UDP-vojo ne disponeblas; la decida tabelo ne redonas ĉi tiun valoron.
- `RelayOnly`: unu flanko estas nekonata aŭ havas malfacile simetrian NAT-on, do nur relajo eblas.

### `PunchProfile` kaj kandidataj adresoj

`PunchProfile` portas `nat`, la antaŭdiran paŝon `stride`, `nonce` por decido pri konfliktoj, kaj ĝis `MAX_CANDIDATE_CNT` `Candidate`-ojn. `Candidate` konsistas el `LinkAddr`, prioritato kaj indiko, ĉu temas pri reflekta adreso. Ĝi efektivigas `Encode` / `Decode` kaj povas esti rekte metita en la ŝarĝon de kontrolmesaĝo.

### `PunchPacket`

Fiksa 32-bajta detekta pakaĵo enhavas post magic-kodo kaj versio sinsekve `kind` (`Ping` / `Pong`), `flag`, `session_token`, `sender_nonce` kaj `seq`; la lastaj 4 bajtoj estas CRC32.

- `ping(session_token, sender_nonce, seq)` generas detektan mesaĝon.
- `pong(local_nonce)` generas respondon.
- `encode_to(buf)` skribas en la buferton kaj redonas la longon.
- `decode_verify(pkt)` kontrolas la longon, magic-kodon, version kaj CRC32.

### `PunchCoordinator`

La kompleta fluo de unu NAT-traverta koordino:

- `negotiate(signal, local, req_id)` interŝanĝas `PunchProfile`-ojn, determinas `GlareRole` laŭ la grandeco de `nonce`, kaj redonas la profilon de la malproksima flanko, la elektitan metodon kaj la rolon.
- `run_strategy(peer_key, role, ctx, strategy)` plenumas la strategion sub protekto de retiriĝo, nigra listo kaj reciproka ŝlosilo por simetria travertado, kaj redonas `Vec<PunchedPath>`.

`resolve_glare` estas determinisma samtempa iniciata decido. `PunchBackoff` eksponente plilongigas la retiriĝon laŭ la nombro de malsukcesoj, `PunchBlacklist` provizore blokas la alian flankon post sinsekvaj malsukcesoj, kaj `SymPunchLock` certigas, ke nur unu peza simetria travertado funkcias samtempe.

### Enkonstruitaj strategioj

- `ConePuncher`: post interŝanĝo de kandidataj adresoj ĝi sendas detektajn mesaĝojn ambaŭdirekte; ĝi taŭgas por konusaj NAT-oj.
- `SymPuncher`: `sym_to_cone()` estas uzata por konusa kontraŭ simetria kombino, kaj `both_easy_sym()` por ambaŭ flankoj kun antaŭvidebla simetrio; interne ĝi uzas `PortSpray` por disŝuti pakaĵojn ĉirkaŭ la antaŭdiritaj havenoj.
- `TcpPuncher`: ĝi reuzas la saman lokan havenon por samtempa TCP-malfermo kaj kontrolas la konekton.

Ili ĉiuj efektivigas `PunchStrategy` kaj liveras `method`, `signal_range`, `initiate` kaj `respond`, kiujn `PunchCoordinator` alvokas.

### `PunchHost` kaj `PunchSignal`

`PunchHost` abstraktas en- kaj eligojn kaj la horloĝon: ĝi asignas kaj liberigas buferojn, ligas UDP, ligas havenaron, faras TCP-samtempan malfermon, dormas, donas la nunan tempon, traktas reflektajn adresojn kaj agordas TTL. La realaj efektivigoj troviĝas en `HioPunchHost` kaj `ObfsPunchHost` de `mpath-hio`, kaj la simulila efektivigo estas `SimPunchHost`.

`PunchSignal` postulas nur sendadon kaj ricevadon de `ControlMsg`. `CtlPunchSignal` povas adapti ajnan `mpath_ctl::ControlChannel` al signala kanalo.

### Rilataj crate-oj

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): NAT-tipoj kaj paŝoj.
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl): kontrolmesaĝoj kaj signalaj kanaloj.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): abstraktoj pri ligoj kaj adresoj.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：Reala socket-gastiganto.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim)：Determinisma gastiganto kaj NAT-simulado.
