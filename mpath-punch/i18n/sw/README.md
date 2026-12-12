# Uratibu wa Kupenya NAT Usio Tegemea Runtime

`mpath-punch` inasimamia kuwaleta njia mbili baada ya NAT: kubadilishana aina za NAT na maeneo ya uchaguzi kwa pande zote mbili, kuchagua mkakati wa moja kwa moja, cone, symmetric au relay, na kutoa mzunguko unaoendelea moja kwa moja kwa shirika baada ya uchunguzi ushalifaulu; iwapo UDP haifai, unaweza kubadilisha kuwa TCP simultaneous open.

crate hii yenyewe haigusii socket wala saa yoyote; I/O yote inapita kupitia `PunchHost`, mwenyuko wote unapita kupitia `PunchSignal`, hivyo mkakati mmoja na mtanda huo unaweza kufanya kazi kwenye runtime halisi ya `hio` [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) au kwenye simulator ya deterministik [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim).

## Matumizi na Vifaa

```rust
//! Inaonyesha jinsi ya kuchagua mkakati wa kupiga baadhi ya NAT kwa kutumia aina za NAT za pande mbili, na kuthibitisha barua pepe za uchunguzi.

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // NAT ya cone inatumia utabiri wa port ya upande wa symmetric kwa NAT ya symmetric inayoweza kutabiriwa
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // Paketi ya uchunguzi imewekwa kwa baibiti 32, na magic na CRC32 checksum
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // Upande mwingine anajibu Pong kwa kutumia nonce yake mwenyewe
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

Mnakili kamili uone [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs).

### Uchaguzi wa Mkakati

`select_punch_method(local, remote)` inaruhusu aina mbili `NatType` kuwa `UdpNatClass` (`Open`, `Cone`, `EasySym`, `HardSym`, `Unknown`), kisha kutafuta kwenye jedwali la maamuzi kupata `PunchMethod`:

- `Direct`: pande zote mbili zipo kwenye mtandao wa umma; muunganisho wa moja kwa moja.
- `Cone`: upande woweko ni open au pande zote mbili ni cone.
- `SymToCone`: mchanganyiko wa cone na symmetric.
- `BothEasySym`: pande zote mbili ni NAT ya symmetric yenye stride inayoweza kutabiriwa.
- `TcpSimOpen`: mtumiaji wa kuita anaweza kuchagua `TcpPuncher` ndiye baada ya njia ya UDP haifai; jedwali la maamuzi halitarudishi hii.
- `RelayOnly`: upande wowako ni si inayojulikana au hard symmetric; inaweza tu kutumia relay.

### `PunchProfile` na Maelezo ya Uchaguzi

`PunchProfile` inabeba `nat`, stride ya utabiri `stride`, `nonce` inayotumika kwa kushambulia migogoro, na `Candidate` hadi `MAX_CANDIDATE_CNT`. `Candidate` inoundwa na `LinkAddr`, ukubwa, na ikiwa ni maeneo ya reflection. Inajadili `Encode` / `Decode`, na inaweza kuwekwa moja kwa moja kwenye mizigo ya barua pepe za udhibiti.

### `PunchPacket`

Paketi ya uchunguzi ya baibiti 32 isiyobadilika; baada ya magic na toleo, kwa mpangilio ni `kind` (`Ping` / `Pong`), `flag`, `session_token`, `sender_nonce`, `seq`, na baibiti 4 za mwisho ni CRC32.

- `ping(session_token, sender_nonce, seq)` inatengeneza uchunguzi.
- `pong(local_nonce)` inatengeneza jibu.
- `encode_to(buf)` inandika na kutarudisha urefu.
- `decode_verify(pkt)` inathibitisha urefu, magic, toleo na CRC32.

### `PunchCoordinator`

Mchakato kamili wa kusanishia uchunguzi mmoja:

- `negotiate(signal, local, req_id)` inabadilishana `PunchProfile`, kutumia ukubwa wa `nonce` kupata `GlareRole`, na kutarudisha profile ya upande wa mbali, mkakati uliouchaguliwa na wadhifa.
- `run_strategy(peer_key, role, ctx, strategy)` inatekeleza mkakati chini ya ulinzi wa backoff, blacklist na mlango wa uchunguzi wa symmetric, ikitarudisha `Vec<PunchedPath>`.

`resolve_glare` ni uamuzi uliotolewa wakati mmoja wa deterministik. `PunchBackoff` inatumia backoff ya kimo kulingana na idadi ya ushindi; `PunchBlacklist` inazama upande wa mbili kwa wakati wa ushindi mfululizo; `SymPunchLock` inahakikisha uchunguzi wa symmetric mmoja tu unafanyika wakati mmoja.

### Mikakati ya Ndani

- `ConePuncher`: baada ya kubadilishana maeneo ya uchaguzi, tumia uchunguzi pande zote mbili; inafaa kwa NAT ya cone.
- `SymPuncher`: `sym_to_cone()` inatumika kwa cone dhidi ya symmetric; `both_easy_sym()` inatumika kwa pande zote mbili zinazoweza kutabiriwa; ndani hutumia `PortSpray` kusamba port za karibu.
- `TcpPuncher`: inarudia port ya ndani ya TCP simultaneous open na kuthibitisha muunganisho.

Zote zinafanyia kazi `PunchStrategy`, zikiwapa `method`, `signal_range`, `initiate` na `respond`; zinaitwa na `PunchCoordinator`.

### `PunchHost` na `PunchSignal`

`PunchHost` inatenga I/O na saa: kujadili/kuokota buffer, kuunganisha UDP, kuunganisha pool ya port, TCP simultaneous open, kutuliza, muda wa sasa, maelezo ya reflection na urekebishishaji TTL. Mwelekeo halisi uone `HioPunchHost` na `ObfsPunchHost` kwenye `mpath-hio`; mwelekeo wa simulator uone `SimPunchHost`.

`PunchSignal` inahitaji tu kutuma na kupokea `ControlMsg`. `CtlPunchSignal` inaweza kufanya `mpath_ctl::ControlChannel` yoyote kuwa mwenyuko wa mwenyuko.

### Cate Zilizoingiana

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): Aina za NAT na stride.
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl): Barua pepe za udhibiti na mwenyuko wa mwenyuko.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): Mzunguko na muundo wa maeneo.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：Mwenyeji halisi wa socket.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim)：Mwenyeji thabiti na simulakisho la NAT.
