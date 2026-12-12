# NAT-tilkoblingskoordinering uavhengig av kjørstid

`mpath-punch` er ansvarlig for å etablere to baner etter NAT: utveksle NAT-typer og kandidatadresser mellom parterne, velge direkte, konisk, symmetrisk eller reléstrategi, og levere en lenke som kan brukes direkte i sesjonen etter at utforsking har lyktes; når UDP ikke er tilgjengelig kan man i stedet bruke samtidighet TCP-åpning.

Selve crate-en berører verken sokler eller klokke; all I/O foregår via `PunchHost`, og all signalering injiseres via `PunchSignal`. Dermed kan samme strategiomfang kjøre på den faktiske `hio`-kjørstiden i [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) eller i den deterministiske simuleringsmiljøet [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim).

## Bruk og grensesnitt

```rust
//! Demonstrerer valg av NAT-tilkoblingsstrategi basert på NAT-typer fra begge parter, samt validering av tilkoblingsutforskningsmeldinger.

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // Konisk NAT bruker symmetrisk side portforutsigelse mot forutsigbar symmetrisk NAT
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // Utforskningspakken er fastsatt til 32 bytes, med magic og CRC32-verifisering
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // Modparten svarer med Pong ved hjelp av sin egen nonce
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

Komplett kode finnes i [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs).

### Strategivalg

`select_punch_method(local, remote)` folder NAT-typer fra begge parter inn til `UdpNatClass` (`Open`, `Cone`, `EasySym`, `HardSym`, `Unknown`) og slår deretter opp i beslutningstabellen for å få `PunchMethod`:

- `Direct`: Begge parter er på offentlig nett, direkte kobling.
- `Cone`:
- `SymToCone`: Kombinasjon av kjegleformet og symmetrisk NAT.
- `BothEasySym`: Begge sider er symmetrisk NAT med forutsigbar steglengde.
- `TcpSimOpen`: Når UDP-stien er utilgjengelig velger kalleren `TcpPuncher` som alternativ; beslutningstabellen returnerer aldri denne.
- `RelayOnly`: Én av sidene er ukjent eller hardt symmetrisk – bare relé kan brukes.

### `PunchProfile` og kandidadresser

`PunchProfile` bærer `nat`, forutsagt steglengde `stride`, `nonce` for konfliktavgjørelse og opptil `MAX_CANDIDATE_CNT` `Candidate`-elementer. `Candidate` består av `LinkAddr`, prioritet og om adressen er refleksjonsadresse. Implementerer `Encode` / `Decode` og kan legges direkte i kontrollmeldingens nyttelast.

### `PunchPacket`

Fast 32-bytes sonderingspakke; etter magic og versjon følger i rekkefølge `kind` (`Ping` / `Pong`), `flag`, `session_token`, `sender_nonce`, `seq`, og de siste 4 byte er CRC32.

- `ping(session_token, sender_nonce, seq)` genererer en sondering.
- `pong(local_nonce)` genererer et svar.
- `encode_to(buf)` skriver og returnerer lengden.
- `decode_verify(pkt)` validerer lengde, magic, versjon og CRC32.

### `PunchCoordinator`

Koordinerer hele prosessen for én portpunch:

- `negotiate(signal, local, req_id)` utveksler `PunchProfile`, fastslår `GlareRole` basert på `nonce`-størrelse og returnerer fjernprofilen, den valgte metoden og rollen.
- `run_strategy(peer_key, role, ctx, strategy)` utfører strategien under beskyttelse av backoff, svarteliste og eksklussiv lås for symmetrisk portpunch, og returnerer `Vec<PunchedPath>`.

`resolve_glare` er en deterministisk avgjørelse ved samtidig initiering. `PunchBackoff` bruker eksponentiell backoff etter antall feil, `PunchBlacklist` forbød midlertidig motparten etter påfølgende feil, og `SymPunchLock` sikrer at kun én tung symmetrisk portpunch kjører om gangen.

### Innebygde strategier

- `ConePuncher`: Etter utveksling av kandidadresser sendes sonderinger i begge retninger; egnet for kjegleformet NAT.
- `SymPuncher`: `sym_to_cone()` for kjegleformet mot symmetrisk, `both_easy_sym()` for forutsigbar symmetrisk på begge sider; internt bruker `PortSpray` til å spre forsøk rundt forutsagte porter.
- `TcpPuncher`: Gjenbruker samme lokale port for TCP-samtidig åpning og validerer koblingen.

De alle implementerer `PunchStrategy` og tilbyr `method`, `signal_range`, `initiate` og `respond`, som kalles av `PunchCoordinator`.

### `PunchHost` og `PunchSignal`

`PunchHost` abstraherer I/O og klokke: allokering/frigjøring av buffere, binding av UDP, binding av portpool, TCP-samtidig åpning, søvn, gjeldende tid, refleksjonsadresse og TTL-innstilling. Reell implementasjon: `HioPunchHost` og `ObfsPunchHost` i `mpath-hio`; simulert implementasjon: `SimPunchHost`.

`PunchSignal` krever kun å sende og motta `ControlMsg`. `CtlPunchSignal` kan tilpasse enhver `mpath_ctl::ControlChannel` til en signalkanal.

### Relaterte crate-er

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): NAT-typer og steglengde.
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl): Kontrollmeldinger og signalkanal.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): Abstraksjon for lenke og adresse.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：ekte socket-vert.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim)：deterministisk vert og NAT-simulering.
