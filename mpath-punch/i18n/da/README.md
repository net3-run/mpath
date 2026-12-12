# NAT-traversal-koordinering uafhængig af køretiden

`mpath-punch` har ansvaret for at åbne to stier efter NAT: udveksle begge parters NAT-type og kandidadresser, vælge strategi for direkte forbinding, kegleformet, symmetrisk eller relay, og efter en vellykket sondering overlevere en til sessionen klar forbindelse; hvis UDP ikke er tilgængelig, kan man i stedet åbne TCP samtidig.

Selv crate'en rører hverken sockets eller ur. Al I/O foregår gennem `PunchHost`, og al signalering føres ind gennem `PunchSignal`. Derfor kan den samme strategi køre både i den virkelige `hio`-køretid [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) og i den deterministiske simulator [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim).

## Brug og grænseflader

```rust
//! ! Demonstrerer valg af traversal-strategi baseret på begge parters NAT-type samt validering af sonderingsmeddelelser.

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // For en kegleformet NAT mod en forudsigelig symmetrisk NAT anvendes portforudsigelse på den symmetriske side
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // Sondepakken er fast på 32 bytes med magic og CRC32-validering
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // Modparten besvarer med en Pong båret af sin egen nonce
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

Den fulde kode findes i [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs).

### Strategivalg

`select_punch_method(local, remote)` reducerer begge parters `NatType` til `UdpNatClass` (`Open`, `Cone`, `EasySym`, `HardSym`, `Unknown`) og slår derefter op i beslutningstabellen for at bestemme `PunchMethod`:

- `Direct`: Begge parter befinder sig på det offentlige net – direkte forbinding.
- `Cone`: Mindst én part er åben, eller begge er kegleformede.
- `SymToCone`: Kombination af kegleformet og symmetrisk NAT.
- `BothEasySym`: Begge parter har symmetriske NAT'er med forudsigelig stride.
- `TcpSimOpen`: Anvendes separat af kaldende part som `TcpPuncher`, når UDP-stien er utilgængelig; beslutningstabellen returnerer ikke denne metode.
- `RelayOnly`: Mindst én part er ukendt eller har en hård symmetrisk NAT – kun relay kan bruges.

### `PunchProfile` og kandidadresser

`PunchProfile` bærer `nat`, den forudsagte stride `stride`, en `nonce` til afgørelse af konflikter samt op til `MAX_CANDIDATE_CNT` `Candidate`-poster. En `Candidate` består af en `LinkAddr`, en prioritet og et flag for, om adressen er en refleksionsadresse. Implementerer `Encode` / `Decode` og kan indsættes direkte i kontrolmeddelelsens payload.

### `PunchPacket`

Den faste sondepakke er på 32 bytes. Efter magic og version følger henholdsvis `kind` (`Ping` / `Pong`), `flag`, `session_token`, `sender_nonce`, `seq`; de sidste 4 bytes er CRC32.

- `ping(session_token, sender_nonce, seq)` genererer en sondering.
- `pong(local_nonce)` genererer et svar.
- `encode_to(buf)` skriver dataene og returnerer længden.
- `decode_verify(pkt)` validerer længde, magic, version og CRC32.

### `PunchCoordinator`

Den fulde proces for at koordinere én traversal:

- `negotiate(signal, local, req_id)` udveksler `PunchProfile`, fastlægger `GlareRole` ud fra `nonce`-værdien og returnerer den fjerne profil, den valgte metode og rollen.
- `run_strategy(peer_key, role, ctx, strategy)` udfører strategien under beskyttelse af backoff, blacklist og mutex-lås for symmetrisk traversal og returnerer `Vec<PunchedPath>`.

`resolve_glare` udløser en deterministisk afgørelse ved samtidig initiering. `PunchBackoff` øger backoff eksponentielt efter hvert fejl. `PunchBlacklist` blokerer midlertidigt modparten efter gentagne fejl. `SymPunchLock` sikrer, at der kun køres én tung symmetrisk traversal ad gangen.

### Indbyggede strategier

- `ConePuncher`: Sender sonderinger begge veje efter udveksling af kandidadresser; anvendes til kegleformede NAT'er.
- `SymPuncher`: `sym_to_cone()` bruges til kegleformet mod symmetrisk, mens `both_easy_sym()` bruges, når begge parter har forudsigelige symmetriske NAT'er; internt anvendes `PortSpray` til at sprøjte omkring de forudsagte porte.
- `TcpPuncher`: Genbruger den samme lokale port til samtidig TCP-åbning og validerer forbindelsen.

Alle implementerer `PunchStrategy` og leverer `method`, `signal_range`, `initiate` og `respond`, som `PunchCoordinator` kalder.

### `PunchHost` og `PunchSignal`

`PunchHost` abstraherer I/O og ur: allokering/frigivelse af buffere, binding af UDP, binding af en portpulje, samtidig TCP-åbning, søvn, aktuelt tidspunkt, refleksionsadresse og TTL-indstilling. De virkelige implementeringer findes som `HioPunchHost` og `ObfsPunchHost` i `mpath-hio`, mens `SimPunchHost` er simulationsimplementeringen.

`PunchSignal` kræver kun, at `ControlMsg` kan sendes og modtages. `CtlPunchSignal` kan tilpasse enhver `mpath_ctl::ControlChannel` til en signaleringskanal.

### Relaterede crates

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): NAT-type og stride.
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl): Kontrolmeddelelser og signaleringskanaler.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): Abstraktioner for forbindelser og adresser.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio): Vært for virkelige sockets.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): Deterministisk vært og NAT-simulering.
