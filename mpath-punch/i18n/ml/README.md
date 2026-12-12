# റൺടൈമുമായി ബന്ധമില്ലാത്ത NAT പങ്ചിങ് ഏകോപനം

`mpath-punch` എന്നത് NAT-ന് ശേഷം രണ്ട് പാതകളും തുറക്കുന്നതിന് ഉത്തരവാദിയാണ്: ഇരുവശത്തെയും NAT തരങ്ങളും സാധ്യതാ വിലാസങ്ങളും കൈമാറുക, നേരിട്ടുള്ള, കോൺ, സിമ്മെട്രിക് അല്ലെങ്കിൽ റിലേ തന്ത്രങ്ങൾ തിരഞ്ഞെടുക്കുക, ഡിറ്റക്ഷൻ വിജയിച്ചാൽ സെഷന് നേരിട്ട് കൈമാറാവുന്ന ലിങ്ക് നൽകുക; UDP ലഭ്യമല്ലെങ്കിൽ TCP സിമൾട്ടേനിയസ് ഓപ്പൺ ഉപയോഗിക്കുകയും ചെയ്യാം.

crate സ്വയം socket-കളോ ക്ലോക്കുകളോ സ്പർശിക്കുന്നില്ല; എല്ലാ I/O-യും `PunchHost` വഴിയും എല്ലാ സിഗ്നലുകളും `PunchSignal` വഴിയും നൽകുന്നതിനാൽ, ഒരേ തന്ത്രം യഥാർഥ `hio` റൺടൈമിലെ [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)-യിലും നിർണായക സിമുലേറ്ററായ [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim)-ലും പ്രവർത്തിപ്പിക്കാം.

## ഉപയോഗവും ഇന്റർഫേസുകളും

```rust
//! ഇരുവശത്തെയും NAT തരങ്ങൾ അനുസരിച്ച് പങ്ചിങ് തന്ത്രം തിരഞ്ഞെടുക്കുന്നതും പങ്ചിങ് ഡിറ്റക്ഷൻ മെസേജുകൾ പരിശോധിക്കുന്നതും പ്രദർശിപ്പിക്കുന്നു.

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // കോൺ NAT, പ്രവചനസാധ്യമായ സിമ്മെട്രിക് NAT-നെതിരെ സിമ്മെട്രിക് വശത്തെ പോർട്ട് പ്രവചനം ഉപയോഗിക്കുന്നു
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // ഡിറ്റക്ഷൻ പാക്കറ്റ് സ്ഥിരമായി 32 ബൈറ്റാണ്; magic-ഉം CRC32 ചെക്കും ഉൾപ്പെടുന്നു
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // എതിർവശം സ്വന്തം nonce ഉപയോഗിച്ച് Pong മറുപടി നൽകുന്നു
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

മുഴുവൻ കോഡും [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs)-ൽ കാണാം.

### തന്ത്ര തിരഞ്ഞെടുപ്പ്

`select_punch_method(local, remote)` എന്നത് ഇരുവശത്തെയും `NatType`-കളെ `UdpNatClass`-ലേക്ക് (`Open`, `Cone`, `EasySym`, `HardSym`, `Unknown`) സംക്ഷിപ്തമാക്കുകയും തുടർന്ന് തീരുമാന പട്ടികയിൽനിന്ന് `PunchMethod` കണ്ടെത്തുകയും ചെയ്യുന്നു:

- `Direct`: ഇരുവശവും പബ്ലിക് നെറ്റ്‌വർക്കിലാണെങ്കിൽ നേരിട്ട് കണക്റ്റ് ചെയ്യുന്നു.
- `Cone`: ഒരു വശമെങ്കിലും Open ആണെങ്കിൽ അല്ലെങ്കിൽ ഇരുവശവും Cone ആണെങ്കിൽ.
- `SymToCone`: Cone-ഉം സിമ്മെട്രിക് NAT-ഉം ചേർന്ന കേസ്.
- `BothEasySym`: ഇരുവശവും പ്രവചനസാധ്യമായ സ്റ്റ്രൈഡുള്ള സിമ്മെട്രിക് NAT ആണെങ്കിൽ.
- `TcpSimOpen`: UDP പാത ലഭ്യമല്ലെങ്കിൽ കോൾ ചെയ്യുന്ന ഭാഗം വേറൊരു `TcpPuncher` തിരഞ്ഞെടുക്കുന്നതാണ്; തീരുമാന പട്ടിക ഇത് തിരികെ നൽകില്ല.
- `RelayOnly`: ഒരു വശത്തെയും അജ്ഞാതമോ ഹാർഡ് സിമ്മെട്രിക് ആയിരിക്കുകയോ ചെയ്താൽ റിലേ വഴി മാത്രം പ്രവർത്തിക്കും.

### `PunchProfile`-ഉം സാധ്യതാ വിലാസങ്ങളും

`PunchProfile`-ൽ `nat`, പ്രവചന സ്റ്റ്രൈഡ് `stride`, കൂട്ടിയിടി തീരുമാനത്തിനുള്ള `nonce`, കൂടാതെ പരമാവധി `MAX_CANDIDATE_CNT` എണ്ണം `Candidate`-കൾ ഉൾപ്പെടുന്നു. ഓരോ `Candidate`-യും `LinkAddr`, പ്രാധാന്യം, റിഫ്ലക്റ്റഡ് വിലാസമാണോ എന്നിവ ഉൾക്കൊള്ളുന്നു. `Encode` / `Decode` നടപ്പിലാക്കിയതിനാൽ ഇത് നേരിട്ട് കൺട്രോൾ മെസേജിന്റെ പേലോഡിൽ ഉൾപ്പെടുത്താം.

### `PunchPacket`

സ്ഥിരമായ 32 ബൈറ്റ് ഡിറ്റക്ഷൻ പാക്കറ്റിൽ magic-നും പതിപ്പിനും ശേഷം ക്രമമായി `kind` (`Ping` / `Pong`), `flag`, `session_token`, `sender_nonce`, `seq` എന്നിവ വരുന്നു; അവസാനത്തെ 4 ബൈറ്റ് CRC32 ആണ്.

- `ping(session_token, sender_nonce, seq)` ഡിറ്റക്ഷൻ പാക്കറ്റ് സൃഷ്ടിക്കുന്നു.
- `pong(local_nonce)` മറുപടി സൃഷ്ടിക്കുന്നു.
- `encode_to(buf)` ബഫറിൽ എഴുതി ദൈർഘ്യം തിരികെ നൽകുന്നു.
- `decode_verify(pkt)` ദൈർഘ്യം, magic, പതിപ്പ്, CRC32 എന്നിവ പരിശോധിക്കുന്നു.

### `PunchCoordinator`

ഒരു പങ്ചിങ് ഏകോപനത്തിന്റെ സമ്പൂർണ പ്രവാഹം:

- `negotiate(signal, local, req_id)` `PunchProfile`-കൾ കൈമാറുകയും `nonce`-ന്റെ വലുപ്പം അനുസരിച്ച് `GlareRole` നിർണയിക്കുകയും എതിർവശത്തെ profile, തിരഞ്ഞെടുത്ത തന്ത്രം, റോൾ എന്നിവ തിരികെ നൽകുകയും ചെയ്യുന്നു.
- `run_strategy(peer_key, role, ctx, strategy)` ബാക്കോഫ്, ബ്ലാക്ക്ലിസ്റ്റ്, സിമ്മെട്രിക് പങ്ചിങ് പരസ്പരവിരുദ്ധ ലോക്ക് എന്നിവയുടെ സംരക്ഷണത്തിൽ തന്ത്രം നിർവഹിച്ച് `Vec<PunchedPath>` തിരികെ നൽകുന്നു.

`resolve_glare` നിർണായകമായി ഒരേസമയം തീരുമാനപ്പെടുത്തൽ ആരംഭിക്കുന്നു. `PunchBackoff` പരാജയസംഖ്യയനുസരിച്ച് എക്സ്പോണൻഷ്യൽ ബാക്കോഫ് നടപ്പിലാക്കുന്നു; `PunchBlacklist` തുടർച്ചയായ പരാജയങ്ങൾക്ക് ശേഷം എതിർവശത്തെ താൽക്കാലികമായി നിരോധിക്കുന്നു; `SymPunchLock` ഒരേ സമയത്ത് ഒരു ഭാരമുള്ള സിമ്മെട്രിക് പങ്ചിങ് മാത്രം പ്രവർത്തിക്കുന്നത് ഉറപ്പാക്കുന്നു.

### ഉൾക്കൊള്ളുന്ന തന്ത്രങ്ങൾ

- `ConePuncher`: സാധ്യതാ വിലാസങ്ങൾ കൈമാറിയ ശേഷം ഇരുവശത്തും ഡിറ്റക്ഷൻ പാക്കറ്റുകൾ അയയ്ക്കുന്നു; Cone NAT-ന് അനുയോജ്യം.
- `SymPuncher`: `sym_to_cone()` Cone-നും സിമ്മെട്രിക് NAT-നുമിടയിലെ കേസിനും `both_easy_sym()` ഇരുവശവും പ്രവചനസാധ്യമായ സിമ്മെട്രിക് NAT ആയ കേസിനും ഉപയോഗിക്കുന്നു; അകത്ത് `PortSpray` ഉപയോഗിച്ച് പ്രവചിത പോർട്ടുകൾക്കരികിൽ പോർട്ടുകൾ സ്പ്രേ ചെയ്യുന്നു.
- `TcpPuncher`: ഒരേ ലോക്കൽ പോർട്ട് വീണ്ടും ഉപയോഗിച്ച് TCP സിമൾട്ടേനിയസ് ഓപ്പൺ നടത്തുകയും കണക്ഷൻ സ്ഥിരീകരിക്കുകയും ചെയ്യുന്നു.

ഇവയെല്ലാം `PunchStrategy` നടപ്പിലാക്കുന്നു; `method`, `signal_range`, `initiate`, `respond` എന്നിവ നൽകുന്നു; `PunchCoordinator` ഇവയെ വിളിക്കുന്നു.

### `PunchHost`-ഉം `PunchSignal`-ഉം

`PunchHost` I/O-യും ക്ലോക്കും ആബ്‌സ്ട്രാക്ട് ചെയ്യുന്നു: ബഫർ അലോകേറ്റ്/ഫ്രീ, UDP ബൈൻഡ്, പോർട്ട് പൂൾ ബൈൻഡ്, TCP സിമൾട്ടേനിയസ് ഓപ്പൺ, സ്ലീപ്പ്, നിലവിലെ സമയം, റിഫ്ലക്റ്റഡ് വിലാസം, TTL ക്രമീകരണം. യഥാർഥ നടപ്പിലാക്കലുകൾ `mpath-hio`-യിലെ `HioPunchHost`, `ObfsPunchHost` എന്നിവയിലും സിമുലേഷൻ നടപ്പിലാക്കൽ `SimPunchHost`-ലും കാണാം.

`PunchSignal`-ന് `ControlMsg` അയയ്ക്കാനും സ്വീകരിക്കാനും മാത്രമാണ് ആവശ്യം. `CtlPunchSignal` ഏതെങ്കിലും `mpath_ctl::ControlChannel`-നെ സിഗ്നലിങ് ചാനലായി അഡാപ്റ്റ് ചെയ്യാം.

### ബന്ധപ്പെട്ട crate-കൾ

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): NAT തരങ്ങളും സ്റ്റ്രൈഡുകളും.
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl): കൺട്രോൾ മെസേജുകളും സിഗ്നലിങ് ചാനലുകളും.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): ലിങ്കുകളുടെയും വിലാസങ്ങളുടെയും ആബ്‌സ്ട്രാക്ഷൻ.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：യഥാർത്ഥ സോക്കറ്റ് ഹോസ്റ്റ്.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim)：നിർണായക ഹോസ്റ്റും NAT സിമുലേഷനും.
