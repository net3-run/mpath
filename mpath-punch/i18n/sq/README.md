# Koordinimi i traversimit të NAT, i pavarur nga runtime

`mpath-punch` është përgjegjës për hapjen e dy rrugëve pas NAT-it: shkëmbe llojet e NAT-it dhe adresat kandidate të të dyja palëve, zgjedh strategjinë e lidhjes së drejtpërdrejtë, konike, simetrike ose relai

`Crate`-i vetë nuk prek as socket-et, as orët; i gjithë I/O-ja kalon përmes `PunchHost`, ndërsa i gjithë sinjalizimi injektohet përmes `PunchSignal`. Prandaj, e njëjta grup strategjish mund të ekzekutojë si në kohën reale `hio` të [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio), ashtu edhe në simulatorin determinist [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim).

## Përdorimi dhe ndërfaqet

```rust
//! Shfaq zgjedhjen e strategjisë së hapjes përmes NAT sipas llojeve NAT të të dyja palëve dhe verifikimin e paketave të skanimit për hapjen përmes NAT.

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // NAT-i konik përdor parashikimin e portit nga ana simetrike për NAT-et simetrike me parashikueshmëri
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // Paketa e skanimit ka madhësi fikse 32 bajta, me `magic` dhe kontroll CRC32
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // Ana tjetër përgjigjet me `Pong`, duke përdorur `nonce`-in e vet
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

Kodi i plotë gjendet te [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs).

### Zgjedhja e strategjisë

`select_punch_method(local, remote)` i redukton `NatType`-et e të dyja palëve në `UdpNatClass` (`Open`, `Cone`, `EasySym`, `HardSym`, `Unknown`), pastaj kërkon në tabelën e vendimmarrjes për të gjetur `PunchMethod`:

- `Direct`: Të dyja palët janë në internetin publik, lidhen drejtpërdrejt.
- `Cone`: Të paktën njëra anë është e hapur ose të dyja janë konike.
- `SymToCone`: Kombinim i konikut me simetrikun.
- `BothEasySym`: Të dyja palët kanë NAT simetrik me hap parashikueshëm.
- `TcpSimOpen`: Thirrësi e zgjedh veçmas `TcpPuncher` kur rruga UDP nuk është e disponueshme; tabela e vendimmarrjes nuk e kthen kurrë këtë vlerë.
- `RelayOnly`: Të paktën njëra anë është e panjohur ose simetrike e fortë, mund të përdoret vetëm relë.

### `PunchProfile` dhe adresat kandidate

`PunchProfile` bart `nat`, hapin e parashikuar `stride`, `nonce`-in për arbitrazh konfliktesh dhe deri në `MAX_CANDIDATE_CNT` `Candidate`. `Candidate` përbëhet nga `LinkAddr`, prioriteti dhe treguesi nëse është adresë reflektuese. Implementon `Encode` / `Decode` dhe mund të vendoset drejtpërdrejt në ngarkesën e mesazheve të kontrollit.

### `PunchPacket`

Paketa e skanimit me madhësi fikse 32 bajta; pas `magic` dhe versionit renditen në radhë `kind` (`Ping` / `Pong`), `flag`, `session_token`, `sender_nonce`, `seq`, ndërsa 4 bajtët e fundit janë CRC32.

- `ping(session_token, sender_nonce, seq)` gjeneron një paketë skanimi.
- `pong(local_nonce)` gjeneron një përgjigje.
- `encode_to(buf)` shkruan në `buf` dhe kthen gjatësinë.
- `decode_verify(pkt)` verifikon gjatësinë, `magic`-un, versionin dhe CRC32.

### `PunchCoordinator`

Procesi i plotë i koordinimit të një seance hapjeje përmes NAT:

- `negotiate(signal, local, req_id)` shkëmben `PunchProfile`-t, përcakton `GlareRole` sipas madhësisë së `nonce`-it dhe kthen profilin e palës tjetër, metodën e zgjedhur dhe rolin.
- `run_strategy(peer_key, role, ctx, strategy)` ekzekuton strategjinë nën mbrojtjen e prapavajtimit (backoff), listës së zezë dhe bllokimit reciprok të hapjes simetrike përmes NAT, duke kthyer `Vec<PunchedPath>`.

`resolve_glare` është arbitrazh determinist i nismës së njëkohshme. `PunchBackoff` bën prapavajtje eksponenciale sipas numrit të dështimeve, `PunchBlacklist` e ndalon përkohësisht palën tjetër pas dështimesh të njëpasnjëshme, `SymPunchLock` siguron që në çdo çast të ekzekutojë vetëm një hapje e rëndë simetrike përmes NAT.

### Strategjitë e integruara

- `ConePuncher`: Pas shkëmbimit të adresave kandidate, dërgon paketa skanimi në të dy drejtimet; e përshtatshme për NAT konik.
- `SymPuncher`: `sym_to_cone()` përdoret për konik kundër simetrik, `both_easy_sym()` përdoret kur të dyja palët janë simetrike me parashikueshmëri; brenda përdor `PortSpray` për të spërkatur porta pranë atyre të parashikuara.
- `TcpPuncher`: Ripërdor të njëjtin port lokal për hapje të njëkohshme TCP dhe verifikim të lidhjes.

Të gjitha implementojnë `PunchStrategy` dhe ofrojnë `method`, `signal_range`, `initiate` dhe `respond`, të cilat thirret nga `PunchCoordinator`.

### `PunchHost` dhe `PunchSignal`

`PunchHost` abstrakton I/O-në dhe orën: shpërndarje/rindarje e tamave, lidhje UDP, lidhje grupi portash, hapje e njëkohshme TCP, gjumë, koha aktuale, adresat reflektuese dhe rregullimi i TTL-së. Implementimet reale shihen te `HioPunchHost` dhe `ObfsPunchHost` në `mpath-hio`, ndërsa implementimi simulues shihet te `SimPunchHost`.

`PunchSignal` kërkon vetëm dërgimin dhe marrjen e `ControlMsg`. `CtlPunchSignal` mund ta përshtatë cilëndo `mpath_ctl::ControlChannel` në një kanal sinjalizimi.

### Crate-t përkatëse

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): Llojet e NAT-it dhe hapat.
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl): Mesazhet e kontrollit dhe kanalet e sinjalizimit.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): Abstraksionet e lidhjeve dhe të adresave.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：Vendpritës i vërtetë socket.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim)：Vendpritës determinist dhe simulim NAT.
