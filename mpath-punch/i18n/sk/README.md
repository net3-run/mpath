# Runtime-nezávislá koordinácia NAT punch-throughu

`mpath-punch` je zodpovedné za prepojenie dvoch trás za NAT: vymieňa NAT typy a kandidátske adresy oboch strán, vyberie stratégiu priameho, konického, symetrického alebo relay pripojenia a po úspešnom prieskume odovzdá traspriamy, ktorú možno priamo využiť v relácii; ak nie je UDP k dispozícii, možno použiť aj simultánny open cez TCP.

Samotný crate nepracuje s socketmi ani s hodinami; všetok I/O prebieha cez `PunchHost`, všetko signalizovanie je injikované cez `PunchSignal`, takže rovnaká sada stratégií môže bežať na reálnom runtime `hio` ([mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)) aj v deterministickom simulátore ([mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim)).

## Použitie a rozhrania

```rust
//! Ukážka: výber punch stratégie podľa NAT typu oboch strán a overenie punch probe správ.

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // Konický NAT voči prediktibilnému symetrickému NATu – predikcia portu na symetrickej strane
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // Probe paket má fixnú veľkosť 32 B s magic a overovaním CRC32
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // Vzdialená strana odpovie Pong so svojím nonce
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

Kompletný kód nájdete v [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs).

### Výber stratégie

`select_punch_method(local, remote)` mapuje NAT typy oboch strán na `UdpNatClass` (`Open`, `Cone`, `EasySym`, `HardSym`, `Unknown`) a podľa rozhodovacej tabuľky vráti `PunchMethod`:

- `Direct`: obe strany sú v publicznej sieti – priame spojenie.
- `Cone`: akákoľvek strana je otvorená, alebo obe strany sú konické.
- `SymToCone`: kombinácia konického a symetrického NATu.
- `BothEasySym`: obe strany majú prediktibilný symetrický NAT s krokom.
- `TcpSimOpen`: volateľ ju zvolí ako alternatívu `TcpPuncher`, keď je UDP trasa nedostupná; rozhodovacia tabuľka ju nevráta.
- `RelayOnly`: akákoľvek strana je neznáma alebo hard symetrická – len relay.

### `PunchProfile` a kandidátske adresy

`PunchProfile` nesie `nat`, prediktovaný krok `stride`, `nonce` pre riešenie konfliktov a najviac `MAX_CANDIDATE_CNT` `Candidate`ov. `Candidate` sa skladá z `LinkAddr`, priorizácie a toho, či ide o reflexívnú adresu. Implementuje `Encode` / `Decode` a dá sa priamo umiestniť do payloadu kontrolnej správy.

### `PunchPacket`

Fixný 32-bajtový probe paket: za magic a verziou nasledujú `kind` (`Ping` / `Pong`), `flag`, `session_token`, `sender_nonce`, `seq`, na konci 4 B CRC32.

- `ping(session_token, sender_nonce, seq)` vygeneruje probe.
- `pong(local_nonce)` vygeneruje odpoveď.
- `encode_to(buf)` zapíše a vráti dĺžku.
- `decode_verify(pkt)` overí dĺžku, magic, verziu aj CRC32.

### `PunchCoordinator`

Kompletný priebeh jedného punch-throughu:

- `negotiate(signal, local, req_id)` vymení `PunchProfile` oboch strán, podľa veľkosti `nonce` určí `GlareRole` a vráti vzdialený profil, vybranú metódu a rolu.
- `run_strategy(peer_key, role, ctx, strategy)` vykoná stratégiu pod ochranou backoffu, blacklistu a symetrického punch mutexu a vráti `Vec<PunchedPath>`.

`resolve_glare` je deterministické riešenie simultánneho startu. `PunchBackoff` exponenciálne spomaľuje podľa počtu zlyhaní, `PunchBlacklist` dočasne zablokuje vzdialenú stranu po opakovaných zlyhaniach, `SymPunchLock` zaručí, že v danom momente beží len jeden ťažký symetrický punch.

### Vstavané stratégie

- `ConePuncher`: po vymeneneí kandidátskych adries posiela probes obojsmerne; vhodné pre konický NAT.
- `SymPuncher`: `sym_to_cone()` pre konický voči symetrickému, `both_easy_sym()` pre dva prediktibilné symetrické NATy; vo vnútri používa `PortSpray` na strek okolia prediktovaných portov.
- `TcpPuncher`: používa rovnaký lokálny port na simultánny TCP open a overenie spojenia.

Všetky implementujú `PunchStrategy`, poskytujú `method`, `signal_range`, `initiate` a `respond`; volané cez `PunchCoordinator`.

### `PunchHost` a `PunchSignal`

`PunchHost` abstrahuje I/O a hodiny: alokovanie a uvoľňovanie buffrov, viazanie UDP, viazanie portového poolu, simultánny TCP open, spánok, aktuálny čas, reflexívne adresy a nastavenie TTL. Reálne implementácie: `HioPunchHost` a `ObfsPunchHost` v `mpath-hio`, simulačná implementácia: `SimPunchHost`.

`PunchSignal` vyžaduje len odosielanie a prijímanie `ControlMsg`. `CtlPunchSignal` dokáže adaptovať ľubovoľné `mpath_ctl::ControlChannel` na signalizačný kanál.

### Súvisiace crate

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): NAT typy a kroky.
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl): kontrolné správy a signalizačné kanály.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): abstrakcie trás a adries.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：Skutočný socketový hostiteľ.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim)：Deterministický hostiteľ a simulácia NAT.
