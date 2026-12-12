# NAT-träffkoordinering som inte är beroende av körtid

`mpath-punch` ansvarar för att öppna de två vägarna efter NAT: den utbyter båda parters NAT-typer och kandidadresser, väljer en policy för direktanslutning, konisk, symmetrisk eller relä, och överlämnar efter en lyckad sondering en länk som direkt kan användas av sessionen; när UDP inte är tillgängligt kan även TCP öppnas samtidigt.

Själva crate-modulen rör varken sockets eller klockan. All I/O sker via `PunchHost` och all signalering injiceras via `PunchSignal`. Därför kan samma policy köras både i den verkliga `hio`-miljön [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) och i den deterministiska simulatorn [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim).

## Användning och gränssnitt

```rust
//! Demonstrerar hur man väljer en NAT-träffpolicy baserat på båda parters NAT-typer och validerar sonderingsmeddelanden.

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // För en konisk NAT mot en symmetrisk NAT med förutsägbar port används portförutsägelse på den symmetriska sidan.
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // Sonderingspaketet är fast 32 byte stort och innehåller en magic-kod samt CRC32-kontroll.
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // Motparten svarar med en Pong som innehåller sin egen nonce.
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

Se [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs) för fullständig kod.

### Policyval

`select_punch_method(local, remote)` mappar båda parters `NatType` till `UdpNatClass` (`Open`, `Cone`, `EasySym`, `HardSym`, `Unknown`) och slår sedan upp `PunchMethod` i en besluts-tabell:

- `Direct`: båda befinner sig på det publika internet och ansluts direkt.
- `Cone`: antingen en part är öppen eller båda är koniska.
- `SymToCone`: en kombination av konisk och symmetrisk.
- `BothEasySym`: båda har symmetriska NAT:er med förutsägbar steglängd.
- `TcpSimOpen`: anroparen väljer separat en `TcpPuncher` när UDP-vägen inte är tillgänglig; besluts-tabellen returnerar aldrig detta alternativ.
- `RelayOnly`: antingen en parts typ är okänd eller den är hårt symmetrisk, så endast relä kan användas.

### `PunchProfile` och kandidadresser

`PunchProfile` innehåller `nat`, den förutsagda steglängden `stride`, en `nonce` för att avgöra konflikter samt upp till `MAX_CANDIDATE_CNT` `Candidate`-objekt. En `Candidate` består av en `LinkAddr`, en prioritet och en flagga som anger om det är en reflekterad adress. Implementerar `Encode` / `Decode` och kan placeras direkt i nyttolasten för kontrollmeddelanden.

### `PunchPacket`

Det fasta 32 byte stora sonderingspaketet innehåller efter magic-koden och versionen i tur och ordning `kind` (`Ping` / `Pong`), `flag`, `session_token`, `sender_nonce` och `seq`. De sista 4 bytena är CRC32.

- `ping(session_token, sender_nonce, seq)` genererar en sondering.
- `pong(local_nonce)` genererar ett svar.
- `encode_to(buf)` skriver till bufferten och returnerar längden.
- `decode_verify(pkt)` validerar längd, magic-kod, version och CRC32.

### `PunchCoordinator`

Hela flödet för att koordinera en NAT-träff:

- `negotiate(signal, local, req_id)` utbyter `PunchProfile`, bestämmer `GlareRole` utifrån nonce-värden och returnerar fjärrprofilen, den valda metoden samt rollen.
- `run_strategy(peer_key, role, ctx, strategy)` exekverar policyn under skydd av backoff, svartlista och ömsesidig utestängning för symmetrisk NAT-träffning, och returnerar en `Vec<PunchedPath>`.

`resolve_glare` initierar en deterministisk konfliktavgörning. `PunchBackoff` ökar backoffen exponentiellt efter misslyckanden, `PunchBlacklist` blockerar tillfälligt motparten efter upprepade misslyckanden, och `SymPunchLock` säkerställer att endast en tung symmetrisk NAT-träffning körs åt gången.

### Inbyggda policyer

- `ConePuncher`: skickar sonderingar åt båda håll efter att kandidadresser utbytts; lämplig för koniska NAT:er.
- `SymPuncher`: `sym_to_cone()` används för konisk mot symmetrisk, medan `both_easy_sym()` används när båda har förutsägbara symmetriska NAT:er; internt används `PortSpray` för att spraya portar i närheten av de förutsagda portarna.
- `TcpPuncher`: återanvänder samma lokala port för TCP-samtidig öppning och validerar anslutningen.

De implementerar alla `PunchStrategy` och tillhandahåller `method`, `signal_range`, `initiate` och `respond`, vilka anropas av `PunchCoordinator`.

### `PunchHost` och `PunchSignal`

`PunchHost` abstraherar I/O och klocka: buffertallokering/frigörning, UDP-bindning, portpoolbindning, simultan TCP-öppning, sömn, aktuell tid, reflektionsadresser och TTL-inställning. Verkliga implementationer finns i `HioPunchHost` och `ObfsPunchHost` i `mpath-hio`; simuleringar i `SimPunchHost`.

`PunchSignal` kräver endast sändning och mottagning av `ControlMsg`. `CtlPunchSignal` kan anpassa valfri `mpath_ctl::ControlChannel` till en signaleringskanal.

### Relaterade crates

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): NAT-typer och steglängd.
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl): Kontrollmeddelanden och signaleringskanaler.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): Länk- och adressabstraktioner.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio): Verklig socket-värd.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): Deterministisk värd och NAT-simulering.
