# Koordinace pronikání NAT nezávislá na runtime

`mpath-punch` zodpovídá za otevření dvou cest za NAT: vymění NAT typy a kandidátní adresy obou stran, vybere přímou, kuželovou, symetrickou nebo relay strategii a po úspěšném sondování předá spojení přímo použitelné pro relaci; pokud UDP není dostupné, lze přepnout na TCP simultánní otevření.

Samotný crate se nedotýká socketů ani hodin, veškerá I/O prochází přes `PunchHost`, veškerá signalizace se injikuje přes `PunchSignal`, takže stejná sada strategií může běžet na skutečném runtime `hio` v [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) i v deterministické simulaci [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim).

## Použití a rozhraní

```rust
//! Ukazuje výběr strategie pronikání podle NAT typů obou stran a ověření sondovacích zpráv.

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // Kuželový NAT používá predikci portu na symetrické straně pro predikovatelný symetrický NAT
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // Sondovací paket má pevných 32 bajtů, s magic a kontrolou CRC32
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // Protějšek odpovídá Pong se svým nonce
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

Celý kód najdete v [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs).

### Výběr strategie

`select_punch_method(local, remote)` složí `NatType` obou stran na `UdpNatClass` (`Open`, `Cone`, `EasySym`, `HardSym`, `Unknown`) a poté vyhledá v rozhodovací tabulce `PunchMethod`:

- `Direct`: Obě strany jsou v public síti, přímé spojení.
- `Cone`: Je-li kterákoli strana open nebo obě cone.
- `SymToCone`: Kombinace kuželové a symetrické.
- `BothEasySym`: Obě strany mají symetrický NAT s predikovatelným krokem.
- `TcpSimOpen`: Volající strana ji případně použije jako `TcpPuncher`, když UDP cesta není dostupná; rozhodovací tabulka ji nevrací.
- `RelayOnly`: Je-li kterákoli strana neznámá nebo hard sym, lze použít jen relay.

### `PunchProfile` a kandidátní adresy

`PunchProfile` nese `nat`, predikovaný krok `stride`, `nonce` pro rozhodování o kolizích a maximálně `MAX_CANDIDATE_CNT` kandidátů `Candidate`. `Candidate` se skládá z `LinkAddr`, priority a toho, zda jde o reflexní adresu. Implementuje `Encode` / `Decode` a lze ho přímo umístit do nákladu řídicí zprávy.

### `PunchPacket`

Pevných 32 bajtů sondovací paket: za magic a verzí následuje `kind` (`Ping` / `Pong`), `flag`, `session_token`, `sender_nonce`, `seq`, posledních 4 bajty je CRC32.

- `ping(session_token, sender_nonce, seq)` vytvoří sondu.
- `pong(local_nonce)` vytvoří odpověď.
- `encode_to(buf)` zapíše a vrátí délku.
- `decode_verify(pkt)` ověří délku, magic, verzi a CRC32.

### `PunchCoordinator`

Celý průběh jedné koordinace pronikání:

- `negotiate(signal, local, req_id)` vymění `PunchProfile`, podle velikosti `nonce` určí `GlareRole` a vrátí vzdálený profil, vybranou metodu a roli.
- `run_strategy(peer_key, role, ctx, strategy)` provede strategii pod ochranou backoffu, blacklistu a mutexu symetrického pronikání, vrátí `Vec<PunchedPath>`.

`resolve_glare` je deterministické rozhodnutí o současném startu. `PunchBackoff` dělá exponenciální backoff podle počtu selhání, `PunchBlacklist` dočasně zakáže protějška po sérii selhání, `SymPunchLock` zajišťuje, že v jednom okamžiku běží jen jedno těžké symetrické pronikání.

### Vestavěné strategie

- `ConePuncher`: Po výměně kandidátních adres posílá sondy obojstranně, vhodné pro kuželový NAT.
- `SymPuncher`: `sym_to_cone()` pro cone proti sym, `both_easy_sym()` pro obě strany s predikovatelným sym; vnitřně používá `PortSpray` k postříkání v okolí predikovaných portů.
- `TcpPuncher`: Znovu použije stejný lokální port pro TCP simultánní otevření a ověření spojení.

Všechny implementují `PunchStrategy`, poskytují `method`, `signal_range`, `initiate` a `respond`, volané `PunchCoordinator`.

### `PunchHost` a `PunchSignal`

`PunchHost` abstrahuje I/O a hodiny: alokace/uvolnění bufferů, bind UDP, bind portového poolu, TCP simultánní otevření, spánek, aktuální čas, reflexní adresy a nastavení TTL. Skutečné implementace najdete v `HioPunchHost` a `ObfsPunchHost` v `mpath-hio`, simulační implementace v `SimPunchHost`.

`PunchSignal` vyžaduje pouze odeslání a příjem `ControlMsg`. `CtlPunchSignal` umožňuje adaptovat libovolný `mpath_ctl::ControlChannel` na signální kanál.

### Související crate

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): NAT typy a kroky.
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl): Řídicí zprávy a signální kanály.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): Abstrakce spojů a adres.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio): Skutečný host pro sokety.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): Deterministický host a simulace NAT.
