# NAT-tråkkingkoordinering som ikkje er knytt til køyretid

`mpath-punch` har ansvaret for å opne to ruter etter NAT: utveksle NAT-type og kandidadressar mellom partane, velje strategi for direktekopling, kjegleform, symmetrisk eller relé, og levere ved vellukka oppdaging ei lenkje som kan sendast direkte til økta; når UDP ikkje er tilgjengeleg kan ein bruke TCP til samstundes opning.

Sjølve crate-en rører ikkje sokklar eller klokka; all I/O går gjennom `PunchHost`, og all signalering blir injisert gjennom `PunchSignal`. Difor kan den same strategien køyre både i den faktiske `hio`-køyretida [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) og i den deterministiske simulatoren [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim).

## Bruk og grensesnitt

```rust
//! Demonstrerer korleis ein vel tråkkingstrategi ut frå NAT-typeane til begge partar og validerer tråkkingssøkjebod.

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // Kjegleforma NAT nyttar prediksjon av porten på den symmetriske sida mot føreseieleg symmetrisk NAT
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // Søkjebodet er fast på 32 byte og inneheld magic og CRC32-validering
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // Motparten svarar med Pong og sin eigen nonce
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

Den fullstendige koden finst i [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs).

### Strategival

`select_punch_method(local, remote)` reduserer `NatType`-verdiane til begge partar til `UdpNatClass` (`Open`, `Cone`, `EasySym`, `HardSym`, `Unknown`) og slår deretter opp i avgjerdstabellen for å finne `PunchMethod`:

- `Direct`: Begge partar ligg på offentleg nett og blir kopla direkte saman.
- `Cone`: Éin av partane er open, eller begge er kjegleforma.
- `SymToCone`: Kombinering av kjegleforma og symmetrisk.
- `BothEasySym`: Begge partane har symmetrisk NAT med føreseieleg steglengd.
- `TcpSimOpen`: Anroparen vel sjølv ein `TcpPuncher` når UDP-ruta ikkje er tilgjengeleg. Avgjerdstabellen returnerer aldri denne.
- `RelayOnly`: Éin av partane er ukjend eller har hard symmetri, så ein kan berre bruke relé.

### `PunchProfile` og kandidadressar

`PunchProfile` inneheld `nat`, den føresagde steglengda `stride`, ein `nonce` som blir brukt til å avgjere konflikter, og opptil `MAX_CANDIDATE_CNT` `Candidate`-objekt. `Candidate` består av `LinkAddr`, prioritet og om det er ein reflektert adresse. Implementerer `Encode` / `Decode`, og kan leggjast direkte i nyttelasten til kontrollmeldingar.

### `PunchPacket`

Det faste 32-byte-søkjebodet inneheld etter magic og versjon i rekkjefølgje `kind` (`Ping` / `Pong`), `flag`, `session_token`, `sender_nonce`, `seq`, med 4 byte CRC32 i slutten.

- `ping(session_token, sender_nonce, seq)` lagar eit søkjebod.
- `pong(local_nonce)` lagar eit svarbod.
- `encode_to(buf)` skriv til og gjev att lengda.
- `decode_verify(pkt)` sjekkar lengd, magic, versjon og CRC32.

### `PunchCoordinator`

Koordinerar heile prosessen for éin hulling:

- `negotiate(signal, local, req_id)` utvekslar `PunchProfile`, bestemmer `GlareRole` ut frå `nonce`-storleik og gjev att fjernprofil, vald metode og rolle.
- `run_strategy(peer_key, role, ctx, strategy)` kjører strategien under vern av avstandstaking, svarteliste og ekskludingslås for symmetrisk hulling, og gjev att `Vec<PunchedPath>`.

`resolve_glare` er eit deterministisk dømeom om begge startar samstundes. `PunchBackoff` trekkar seg eksponensielt tilbake etter antal feil, `PunchBlacklist` blockerer motparten midlertidig etter kontinuerlege feil, og `SymPunchLock` sikrar at berre éin tung symmetrisk hulling kjører om gonger.

### Innbygde strategiar

- `ConePuncher`: Utvekslar kandidatak adressar og sender søkjebod i begge retningar, eigna for kjegle-NAT.
- `SymPuncher`: `sym_to_cone()` for kjegle mot symmetrisk, `both_easy_sym()` for begge partar med forutsigbar symmetrisk; internt bruker `PortSpray` for å spreie i nærleiken av forventa port.
- `TcpPuncher`: Gjer bruk av same lokale port for samtidig TCP-oppretting og verifiserer tilkoblinga.

Dei alle implementerer `PunchStrategy` og gir `method`, `signal_range`, `initiate` og `respond`, kalla av `PunchCoordinator`.

### `PunchHost` og `PunchSignal`

`PunchHost` abstraherer I/O og klokke: tildeling/gjenvinning av buffar, binding av UDP, binding av portpool, samtidig TCP-oppretting, søvn, gjeldande tid, refleksjonsadresse og TTL-setjing. Reelle implementeringar finn ein i `mpath-hio` som `HioPunchHost` og `ObfsPunchHost`, simuleringsimplementeringar i `SimPunchHost`.

`PunchSignal` krev berre sending og mottak av `ControlMsg`. `CtlPunchSignal` kan tilpasse valdeleg `mpath_ctl::ControlChannel` til ein signalkanal.

### Relaterte cratear

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): NAT-typar og stegstørleik.
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl): Kontrollsøkmeldingar og signalkanalar.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): Abstraksjonar for lenker og adressar.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：Vert for sanne socketar.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim)：Deterministisk vert og NAT-simulering.
