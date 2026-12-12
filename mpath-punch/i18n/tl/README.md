# Koordinasyon sa NAT hole punching na hindi nakadepende sa runtime

Ang `mpath-punch` ang responsable sa pagbubukas ng dalawang path pagkatapos ng NAT: pinagpalit nito ang NAT type at mga candidate address ng magkabilang panig, napipili ang estratehiyang direct, cone, symmetric, o relay, at kapag matagumpay ang pag-detect, ibinibigay nito ang link na direktang maaaring ikabit sa session; kung hindi magamit ang UDP, maaari ring lumipat sa TCP simultaneous open.

Hindi direktang ginagamit ng crate ang mga socket o clock; lahat ng I/O ay dumadaan sa `PunchHost`, at lahat ng signaling ay ipinapasok sa pamamagitan ng `PunchSignal`. Dahil dito, ang parehong set ng estratehiya ay maaaring patakbuhin sa totoong `hio` runtime sa [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio), gayundin sa deterministic na simulator na [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim).

## Paggamit at interface

```rust
//! Ipinapakita nito kung paano pumili ng estratehiya sa hole punching batay sa NAT type ng magkabilang panig, at kung paano i-verify ang mga detection packet.

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // Ang Cone NAT laban sa predictable na Symmetric NAT ay gumagamit ng port prediction sa symmetric side.
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // Ang detection packet ay may takdang 32 na byte, kasama ang magic at CRC32 checksum.
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // Tumatugon ang kabilang panig ng Pong gamit ang sarili nitong nonce.
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

Ang kumpletong code ay makikita sa [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs).

### Pagpili ng estratehiya

Ang `select_punch_method(local, remote)` ay nagsusulat sa `UdpNatClass` (`Open`, `Cone`, `EasySym`, `HardSym`, `Unknown`) ang `NatType` ng magkabilang panig, pagkatapos ay tinitingnan ang decision table para makuha ang `PunchMethod`:

- `Direct`: Parehong nasa public network ang magkabilang panig, direkta ang koneksyon.
- `Cone`: Open ang isang panig, o parehong Cone ang magkabilang panig.
- `SymToCone`: Kombinasyon ng Cone at Symmetric.
- `BothEasySym`: Parehong may predictable na stride ang Symmetric NAT ng magkabilang panig.
- `TcpSimOpen`: Ang caller ang magpupili ng `TcpPuncher` kapag hindi magamit ang UDP path; hindi ibinabalik nito ang decision table.
- `RelayOnly`: Unknown o HardSymmetric ang isang panig, kaya relay lang ang magagamit.

### `PunchProfile` at mga candidate address

Ang `PunchProfile` ay may `nat`, predicted stride na `stride`, `nonce` para sa pagresolba ng conflict, at hanggang `MAX_CANDIDATE_CNT` na `Candidate`. Bawat `Candidate` ay binubuo ng `LinkAddr`, priority, at flag kung reflected address ito. Nagpapatupad ng `Encode` / `Decode`, kaya maaari itong direktang ilagay sa payload ng control message.

### `PunchPacket`

Ang fixed 32-byte na detection packet ay may susunod na layout pagkatapos ng magic at version: `kind` (`Ping` / `Pong`), `flag`, `session_token`, `sender_nonce`, `seq`; ang huling 4 na byte ay CRC32.

- Ang `ping(session_token, sender_nonce, seq)` ay bumubuo ng detection packet.
- Ang `pong(local_nonce)` ay bumubuo ng response.
- Ang `encode_to(buf)` ay nagsusulat sa buffer at nagbabalik ng haba.
- Ang `decode_verify(pkt)` ay nag-che-check ng haba, magic, version, at CRC32.

### `PunchCoordinator`

Ang kumpletong proseso ng iisang round ng koordinasyon sa hole punching:

- Ang `negotiate(signal, local, req_id)` ay nagpapalitan ng `PunchProfile`, tinutukoy ang `GlareRole` batay sa laki ng `nonce`, at ibinabalik ang remote profile, napiling method, at role.
- Ang `run_strategy(peer_key, role, ctx, strategy)` ay nagpapatupad ng estratehiya sa ilalim ng proteksyon ng backoff, blacklist, at mutual exclusion lock para sa symmetric punching, at nagbabalik ng `Vec<PunchedPath>`.

Ang `resolve_glare` ay isang deterministic na arbitration ng sabay na pagpapaandar. Ang `PunchBackoff` ay nagsasagawa ng exponential backoff batay sa bilang ng pagkabigo; ang `PunchBlacklist` ay pansamantalang ibinabara ang kabilang panig pagkatapos ng sunud-sunod na pagkabigo; tinitiyak ng `SymPunchLock` na iisa lang ang tumatakbong heavy symmetric punching sa isang tagal.

### Mga built-in na estratehiya

- `ConePuncher`: Pagkatapos magpalitan ng mga candidate address, magpapadala ng detection packet sa magkabilang direksyon; angkop para sa Cone NAT.
- `SymPuncher`: Ginagamit ang `sym_to_cone()` para sa Cone laban sa Symmetric, at ang `both_easy_sym()` para sa parehong predictable na Symmetric; sa loob, gumagamit ng `PortSpray` para mag-spray sa mga port malapit sa predicted port.
- `TcpPuncher`: Ginagamit muli ang parehong local port para sa TCP simultaneous open at nagbe-verify ng koneksyon.

Lahat sila ay nagpapatupad ng `PunchStrategy` at nag-aalok ng `method`, `signal_range`, `initiate`, at `respond`, na tinatawag ng `PunchCoordinator`.

### `PunchHost` at `PunchSignal`

Ang `PunchHost` ay nag-a-abstract ng I/O at clock: allocate at recycle ng buffer, bind ng UDP, bind ng port pool, TCP simultaneous open, sleep, kasalukuyang oras, reflected address, at TTL settings. Ang mga totoong implementasyon ay nasa `HioPunchHost` at `ObfsPunchHost` ng `mpath-hio`; ang simulated implementasyon ay nasa `SimPunchHost`.

Ang `PunchSignal` ay nangangailangan lamang na makapagpadala at makatanggap ng `ControlMsg`. Ang `CtlPunchSignal` ay maaaring mag-adapt ng anumang `mpath_ctl::ControlChannel` para maging signaling channel.

### Mga kaugnay na crate

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): NAT type at stride.
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl): Control message at signaling channel.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): Abstraction para sa link at address.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：tunay na socket na host。
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim)：deterministic na host at simulasyon ng NAT。
