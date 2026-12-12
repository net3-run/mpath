# રનટાઇમથી સ્વતંત્ર NAT પંચિંગ સંનિષ્ઠન

`mpath-punch` NAT પછી બે પાથને જોડવાની જવાબદારી સંભાળે છે: બંને પક્ષોના NAT પ્રકાર અને ઉમેદવાર સરનામાંની આપ-લે કરે છે, સીધા કનેક્શન, કોન, સિમેટ્રિક અથવા રિલે સ્ટ્રેટેજી પસંદ કરે છે, અને ડિટેક્શન સફળ થયા પછી સીધી રીતે સેશનને સોંપી શકાય એવી લિંક આપે છે; UDP ઉપલબ્ધ ન હોય ત્યારે TCP સિમલ્ટેનિયસ ઓપન પર પણ ફેરવી શકાય છે.

crate પોતે socket અને ક્લોક સાથે સીધો સંપર્ક કરતો નથી; તમામ I/O `PunchHost` દ્વારા અને તમામ સિગ્નલિંગ `PunchSignal` દ્વારા ઇન્જેક્ટ થાય છે. તેથી એક જ સ્ટ્રેટેજી વાસ્તવિક `hio` રનટાઇમના [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) પર પણ અને નિર્ધારિત સિમ્યુલેટર [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim)માં પણ ચાલી શકે છે.

## ઉપયોગ અને ઇન્ટરફેસ

```rust
//! બંને પક્ષોના NAT પ્રકાર અનુસાર પંચિંગ સ્ટ્રેટેજી પસંદ કરવાનું અને પંચિંગ ડિટેક્શન પેકેટની ચકાસણી કરવાનું પ્રદર્શન.

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // કોન NAT અને અનુમાન કરી શકાય તેવા સિમેટ્રિક NAT વચ્ચે સિમેટ્રિક પક્ષના પોર્ટની આગાહીનો ઉપયોગ કરે છે.
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // ડિટેક્શન પેકેટનું કદ સ્થિર 32 બાઇટ છે, magic અને CRC32 ચેકસમ સાથે.
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // સામેનો પક્ષ પોતાના nonce સાથે Pongનો જવાબ આપે છે.
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

સંપૂર્ણ કોડ [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs)માં જુઓ.

### સ્ટ્રેટેજી પસંદગી

`select_punch_method(local, remote)` બંને પક્ષોના `NatType`ને `UdpNatClass`（`Open`、`Cone`、`EasySym`、`HardSym`、`Unknown`）માં સંક્ષિપ્ત કરે છે, પછી નિર્ણય-તાલિકામાંથી `PunchMethod` શોધે છે:

- `Direct`: બંને પક્ષો સાર્વજનિક નેટવર્ક પર હોય તો સીધી રીતે જોડાય.
- `Cone`: કોઈ એક પક્ષ Open હોય અથવા બંને Cone હોય.
- `SymToCone`: Cone અને સિમેટ્રિકનું સંયોજન.
- `BothEasySym`: બંને પક્ષોના સિમેટ્રિક NATનો સ્ટ્રેઇડ અનુમાન કરી શકાય.
- `TcpSimOpen`: UDP પાથ ઉપલબ્ધ ન હોય ત્યારે કોલર અલગથી `TcpPuncher` પસંદ કરે છે; નિર્ણય-તાલિકા આ મેથડ પાછી આપતી નથી.
- `RelayOnly`: કોઈ એક પક્ષનો પ્રકાર અજ્ઞાત અથવા HardSym હોય તો માત્ર રિલેનો ઉપયોગ કરી શકાય.

### `PunchProfile` અને ઉમેદવાર સરનામાં

`PunchProfile`માં `nat`, અનુમાન સ્ટ્રેઇડ `stride`, સંઘર્ષના નિર્ણય માટેનો `nonce`, અને વધુમાં વધુ `MAX_CANDIDATE_CNT` `Candidate` હોય છે. `Candidate`માં `LinkAddr`, પ્રાથમિકતા અને તે રિફ્લેક્ટેડ સરનામું છે કે નહીં તેની માહિતી સામેલ છે. તે `Encode` / `Decode` અમલીકરણ કરે છે અને સીધું કન્ટ્રોલ મેસેજના પેલોડમાં મૂકી શકાય છે.

### `PunchPacket`

સ્થિર 32-બાઇટ ડિટેક્શન પેકેટમાં magic અને વર્ઝન પછી ક્રમશઃ `kind`（`Ping` / `Pong`）、`flag`、`session_token`、`sender_nonce`、`seq` આવે છે, અને અંતના 4 બાઇટમાં CRC32 હોય છે.

- `ping(session_token, sender_nonce, seq)` ડિટેક્શન પેકેટ બનાવે છે.
- `pong(local_nonce)` જવાબ પેકેટ બનાવે છે.
- `encode_to(buf)` ડેટા લખીને લંબાઈ પાછી આપે છે.
- `decode_verify(pkt)` લંબાઈ, magic, વર્ઝન અને CRC32ની ચકાસણી કરે છે.

### `PunchCoordinator`

એક વખતના પંચિંગ સંનિષ્ઠનની સંપૂર્ણ પ્રક્રિયા:

- `negotiate(signal, local, req_id)` `PunchProfile`ની આપ-લે કરે છે, `nonce`ના મૂલ્યના આધારે `GlareRole` નક્કી કરે છે અને દૂરનો profile, પસંદ કરાયેલ મેથડ તથા ભૂમિકા પાછી આપે છે.
- `run_strategy(peer_key, role, ctx, strategy)` backoff, blacklist અને symmetric punch mutex lock ની રક્ષા હેઠળ strategy ચલાવે છે અને `Vec<PunchedPath>` પરત કરે છે.

`resolve_glare` નિર્ધારિત simultaneous-initiate arbitration છે. `PunchBackoff` નિષ્ફળતાની સંખ્યા પ્રમાણે exponential backoff કરે છે, `PunchBlacklist` ક્રમિક નિષ્ફળતા પછી peer ને અસ્થાયી રીતે ban કરે છે, અને `SymPunchLock` એક જ સમયે ફક્ત એક heavy symmetric punch ચલાવવાની ખાતરી આપે છે.

### ગ્રુહીત strategies

- `ConePuncher`: ઉમેદવાર સરનામીઓની વેપારી પછી દ્વિદિશામાં probe મોકલે છે; conical NAT માટે યોગ્ય.
- `SymPuncher`: `sym_to_cone()` conical-to-symmetric માટે, `both_easy_sym()` બંને પાર્ટીઓના predictable symmetric માટે; અંદર `PortSpray` વાપરીને predicted port ની નજીક spray કરે છે.
- `TcpPuncher`: એક જ local port ને reuse કરીને TCP simultaneous open કરે છે અને connection verify કરે છે.

તે બધા `PunchStrategy` implement કરે છે, `method`, `signal_range`, `initiate` અને `respond` પ્રદાન કરે છે, જે `PunchCoordinator` દ્વારા ડાળવાય છે.

### `PunchHost` અને `PunchSignal`

`PunchHost` I/O અને કલાક ને abstract કરે છે: buffer allocation/reclaim, UDP bind, port pool bind, TCP simultaneous open, sleep, વર્તમાન સમય, reflexive address અને TTL સેટિંગ. વાસ્તવિક implementation `mpath-hio` ના `HioPunchHost` અને `ObfsPunchHost` માં છે; simulated implementation `SimPunchHost` માં છે.

`PunchSignal` ફક્ત `ControlMsg` મોકલવા અને પ્રાપ્ત કરવાની જરૂર છે. `CtlPunchSignal` કોઈ પણ `mpath_ctl::ControlChannel` ને signaling channel માં adapt કરી શકે છે.

### સંબંધિત crate

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): NAT પ્રકાર અને stride.
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl): control message અને signaling channel.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): link અને address abstraction.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：વાસ્તવિક socket હોસ્ટ।
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim)：નિર્ધારિત હોસ્ટ અને NAT સિમ્યુલેશન।
