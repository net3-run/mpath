# Runtime-onafhankelijke NAT-holpunch-coördinatie

`mpath-punch` is verantwoordelijk voor het openen van twee paden achter de NAT: het wisselt de NAT-types en kandidaatadressen van beide partijen uit, kiest een strategie voor directe verbinding, kegelvormig, symmetrisch of relay, en levert na een geslaagde detectie een link die direct aan de sessie kan worden doorgegeven; wanneer UDP niet beschikbaar is, kan ook TCP worden gebruikt voor een gelijktijdige opening.

De crate zelf raakt geen sockets of klokken aan. Alle I/O verloopt via `PunchHost` en alle signalering wordt via `PunchSignal` ingebracht. Hierdoor kan dezelfde strategie zowel draaien in de echte `hio`-runtime [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) als in de deterministische simulator [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim).

## Gebruik en interface

```rust
//! Demonstreert het kiezen van een punch-strategie op basis van het NAT-type van beide partijen en het valideren van de detectiepakketten.

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // Een kegelvormige NAT gebruikt poortvoorspelling aan de symmetrische kant ten opzichte van een voorspelbare symmetrische NAT
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // Detectiepakketten zijn vast 32 bytes groot en bevatten een magic-getal en een CRC32-controle
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // De tegenpartij antwoordt met een Pong die zijn eigen nonce bevat
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

De volledige code staat in [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs).

### Strategiekeuze

`select_punch_method(local, remote)` reduceert de `NatType` van beide partijen tot een `UdpNatClass` (`Open`, `Cone`, `EasySym`, `HardSym`, `Unknown`) en raadpleegt vervolgens de beslissingstabel voor de bijbehorende `PunchMethod`:

- `Direct`: beide partijen bevinden zich op het open internet en worden rechtstreeks verbonden.
- `Cone`: een van de partijen is open of beide zijn kegelvormig.
- `SymToCone`: combinatie van kegelvormig en symmetrisch.
- `BothEasySym`: beide partijen hebben een symmetrische NAT met een voorspelbare stapgrootte.
- `TcpSimOpen`: de aanroeper kiest bij afwezigheid van een UDP-pad een aparte `TcpPuncher`; de beslissingstabel retourneert deze niet.
- `RelayOnly`: een van de partijen is onbekend of heeft een harde symmetrische NAT, waardoor alleen relay kan worden gebruikt.

### `PunchProfile` en kandidaatadressen

`PunchProfile` bevat `nat`, de voorspelde stapgrootte `stride`, een `nonce` voor het beslechten van conflicten en maximaal `MAX_CANDIDATE_CNT` `Candidate`-objecten. Een `Candidate` bestaat uit een `LinkAddr`, een prioriteit en een indicator of het een gereflecteerd adres is. Het implementeert `Encode` / `Decode` en kan rechtstreeks in de payload van een besturingsbericht worden geplaatst.

### `PunchPacket`

Een detectiepakket heeft een vaste grootte van 32 bytes. Na de magic en de versie volgen achtereenvolgens `kind` (`Ping` / `Pong`), `flag`, `session_token`, `sender_nonce` en `seq`; de laatste 4 bytes bevatten de CRC32.

- `ping(session_token, sender_nonce, seq)` genereert een detectiepakket.
- `pong(local_nonce)` genereert een antwoord.
- `encode_to(buf)` schrijft de gegevens naar `buf` en retourneert de lengte.
- `decode_verify(pkt)` valideert de lengte, de magic, de versie en de CRC32.

### `PunchCoordinator`

Het volledige proces voor het coördineren van één punch:

- `negotiate(signal, local, req_id)` wisselt `PunchProfile`-objecten uit, bepaalt op basis van de grootte van de `nonce` de `GlareRole` en retourneert het profiel van de tegenpartij, de gekozen methode en de rol.
- `run_strategy(peer_key, role, ctx, strategy)` voert de strategie uit onder bescherming van backoff, een zwarte lijst en een wederzijdse uitsluitingslock voor symmetrische punch, en retourneert een `Vec<PunchedPath>`.

`resolve_glare` start een deterministische arbitraria bij gelijktijdige initiëring. `PunchBackoff` past een exponentiële backoff toe naarmate het aantal mislukkingen toeneemt, `PunchBlacklist` blokkeert de tegenpartij tijdelijk na opeenvolgende mislukkingen, en `SymPunchLock` zorgt ervoor dat op elk moment slechts één zware symmetrische punch wordt uitgevoerd.

### Ingebouwde strategieën

- `ConePuncher`: wisselt kandidaatadressen uit en stuurt vervolgens in beide richtingen detectiepakketten; geschikt voor kegelvormige NAT.
- `SymPuncher`: `sym_to_cone()` wordt gebruikt voor kegelvormig ten opzichte van symmetrisch, en `both_easy_sym()` voor twee voorspelbare symmetrische NAT'en; intern wordt `PortSpray` gebruikt om pakketten te verspreiden rond de voorspelde poorten.
- `TcpPuncher`: hergebruikt dezelfde lokale poort voor een gelijktijdige TCP-opening en verifieert de verbinding.

Ze implementeren allemaal `PunchStrategy` en bieden `method`, `signal_range`, `initiate` en `respond`, die worden aangeroepen door `PunchCoordinator`.

### `PunchHost` en `PunchSignal`

`PunchHost` abstraheert I/O en klokken: buffers toekennen/vrrijgeven, UDP binden, een poortenpool binden, gelijktijdige TCP-opening, slaapintervallen, huidige tijd, gereflecteerde adressen en TTL-instellingen. De echte implementaties zijn `HioPunchHost` en `ObfsPunchHost` in `mpath-hio`; de simulatie-implementatie is `SimPunchHost`.

`PunchSignal` vereist alleen het verzenden en ontvangen van `ControlMsg`. `CtlPunchSignal` kan elke `mpath_ctl::ControlChannel` aanpassen tot een signaleringskanaal.

### Gerelateerde crates

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): NAT-types en stapgroottes.
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl): besturingsberichten en signaleringskanalen.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): abstracties voor links en adressen.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio): De host voor echte sockets.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): De deterministische host en de NAT-simulatie.
