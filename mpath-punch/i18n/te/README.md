# రన్‌టైమ్-స్వతంత్ర NAT పంచ్ కారినేషన్

`mpath-punch` NAT తర్వాత రెండు పాతలను తెరుస్తుంది: రెండు వైపుల NAT రకాలు మరియు అభ్యర్థి చిరునామాలు exchange చేసి, ప్రత్యక్ష, కోన్, సమమితి లేదా రిలే వ్యూహాన్ని ఎంచుకొని, ప్రోబ్ విజయం తర్వాత సెషన్‌కు నేరుగా అందించగల లింక్‌ను అందిస్తుంది; UDP అందుబాటులో లేనప్పుడు TCP సిమల్టేనియస్ ఓపెన్‌కు మారవచ్చు.

crate స్వయంగా socketలు మరియు క్లాక్‌లను తాకదు, అంతా I/O `PunchHost` ద్వారా, అంతా సిగ్నలింగ్ `PunchSignal` ద్వారా inject చేయబడుతుంది, కాబట్టి ఒకే వ్యూహాల సెట్ వాస్తవ `hio` రన్‌టైమ్‌లో [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) మీద పనిచేయవచ్చు, మరియు డెటెర్మినిస్టిక్ సిమ్యులేటర్ [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim) లోనూ పనిచేయవచ్చు.

## ఉపయోగం మరియు ఇంటర్‌ఫేస్

```rust
//! రెండు వైపుల NAT రకాల ప్రకారం పంచ్ వ్యూహాన్ని ఎంచుకుని, పంచ్ ప్రోబ్ పాకెట్లను verify చేసే demo.

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // కోన్ NAT, ప్రిడిక్టబుల్ సమమితి NAT కోసం సమమితి వైపు పోర్ట్ ప్రిడిక్షన్ ఉపయోగిస్తుంది
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // ప్రోబ్ పాకెట్ స్థిరంగా 32 బైట్లు, magic మరియు CRC32 checksum తో
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // వ్యతిరేక వైపు తన nonce తో Pong పంపుతుంది
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

పూర్తి కోడ్ [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs) లో ఉంది.

### వ్యూహం ఎంపిక

`select_punch_method(local, remote)` రెండు వైపుల `NatType` ని `UdpNatClass` కు fold చేస్తుంది (`Open`, `Cone`, `EasySym`, `HardSym`, `Unknown`), తర్వాత డిసీజన్ టేబుల్ నుండి `PunchMethod` ని పొందుతుంది:

- `Direct`: రెండు వైపులా పబ్లిక్ నెట్‌వర్క్‌లో ఉన్నాయి, నేరుగా కనెక్ట్ చేయండి.
- `Cone`: ఏదైనా ఒక వైపు open లేదా రెండు వైపులా కోన్.
- `SymToCone`: కోన్ మరియు సమమితి కలయిక.
- `BothEasySym`: రెండు వైపులా ప్రిడిక్టబుల్ స్ట్రేడ్ ఉన్న సమమితి NAT.
- `TcpSimOpen`: UDP పాత అందుబాటులో లేనప్పుడు caller `TcpPuncher` ని వేరుగా ఎంచుకుంటుంది, డిసీజన్ టేబుల్ ఇది తిరిగి ఇవ్వదు.
- `RelayOnly`: ఏదైనా ఒక వైపు unknown లేదా హార్డ్ సమమితి, రిలే మాత్రమే సాధ్యమే.

### `PunchProfile` మరియు అభ్యర్థి చిరునామాలు

`PunchProfile` `nat`, ప్రిడిక్టెడ్ స్ట్రేడ్ `stride`, గ్లేర్ అర్బిత్రేషన్ కోసం `nonce`, మరియు గరిష్టంగా `MAX_CANDIDATE_CNT` `Candidate` లను కలిగి ఉంటుంది. `Candidate` `LinkAddr`, ప్రాయోగిక్త మరియు రిఫ్లెక్టివ్ చిరునామా అనుగుణంగా ఉంటుంది. `Encode` / `Decode` ని implement చేసి, కంట్రోల్ మెసేజ్ పేలోడ్‌లో నేరుగా ఉంచవచ్చు.

### `PunchPacket`

స్థిరంగా 32 బైట్ ప్రోబ్ పాకెట్, magic మరియు వెర్షన్ తర్వాత `kind` (`Ping` / `Pong`), `flag`, `session_token`, `sender_nonce`, `seq`, చివరి 4 బైట్లు CRC32.

- `ping(session_token, sender_nonce, seq)` ప్రోబ్‌ను ఉత్పత్తి చేస్తుంది.
- `pong(local_nonce)` రెస్పాన్స్‌ను ఉత్పత్తి చేస్తుంది.
- `encode_to(buf)` లిక్కిస్తుంది మరియు పొడవును తిరిగి ఇస్తుంది.
- `decode_verify(pkt)` పొడవు, magic, వెర్షన్ మరియు CRC32 ని verify చేస్తుంది.

### `PunchCoordinator`

ఒక పంచ్‌ను కారినేట్ చేసే పూర్తి ప్రక్రియ:

- `negotiate(signal, local, req_id)` `PunchProfile` exchange చేసి, `nonce` విలువ ఆధారంగా `GlareRole` ని పొంది, రిమోట్ profile, ఎంపికైన పద్ధతి మరియు పాత్రను తిరిగి ఇస్తుంది.
- `run_strategy(peer_key, role, ctx, strategy)` బ్యాక్‌ఆఫ్, బ్లాక్‌లిస్ట్ మరియు సమమితి పంచ్ మ్యుట్యుయల్ ఎక్స్క్లూజన్ లాక్ సమర్థణలో వ్యూహాన్ని అమలుచేస్తుంది, `Vec<PunchedPath>` ని తిరిగి ఇస్తుంది.

`resolve_glare` డెటెర్మినిస్టిక్ సైమల్టేనియస్ ఇనిషీయేషన్ అర్బిత్రేషన్. `PunchBackoff` విఫలం సంఖ్య ఆధారంగా ఎక్స్‌పొనెన్షియల్ బ్యాక్‌ఆఫ్, `PunchBlacklist` కాన్సెక్యూటివ్ విఫలాల తర్వాత పీర్‌ను తాత్కాలికంగా బ్యాన్ చేస్తుంది, `SymPunchLock` ఒకే సమయంలో ఒకే హెవీవీ సమమితి పంచ్ మాత్రమే పనిచేస్తుందని ఖాతరు చేస్తుంది.

### నల్లగనిర్మిత వ్యూహాలు

- `ConePuncher`: అభ్యర్థి చిరునామాలు exchange చేసి ద్విదశా ప్రోబ్‌లు పంపడం, కోన్ NAT కు వర్తిస్తుంది.
- `SymPuncher`: `sym_to_cone()` కోన్-సమమితి కోసం, `both_easy_sym()` రెండు వైపుల ప్రిడిక్టబుల్ సమమితి కోసం; within ప్రిడిక్టెడ్ పోర్ట్ సమీపంలో `PortSpray` ద్వారా spray చేస్తుంది.
- `TcpPuncher`: అదే లోకల్ పోర్ట్‌ను TCP సిమల్టేనియస్ ఓపెన్‌కు రీయూజ్ చేసి కనెక్షన్‌ను verify చేస్తుంది.

అన్నీ `PunchStrategy` ని implement చేసి, `method`, `signal_range`, `initiate` మరియు `respond` ని అందిస్తాయి, `PunchCoordinator` పిలుస్తుంది.

### `PunchHost` మరియు `PunchSignal`

`PunchHost` I/O మరియు క్లాక్‌ను abstract చేస్తుంది: బఫర్ అట్రెషన్/రీలీజ్, UDP బైండింగ్, పోర్ట్ పూల్ బైండింగ్, TCP సిమల్టేనియస్ ఓపెన్, స్లిప్, ప్రస్తుత సమయం, రిఫ్లెక్టివ్ చిరునామా మరియు TTL సెట్టింగ్. వాస్తవ అమలు `mpath-hio` లో `HioPunchHost` మరియు `ObfsPunchHost`, సిమ్యులేటర్ అమలు `SimPunchHost`.

`PunchSignal` కేవలం `ControlMsg` పంపడం మరియు పొందడం అడిగింది. `CtlPunchSignal` ఏదైనా `mpath_ctl::ControlChannel` ని సిగ్నలింగ్ చానెల్‌గా అడాప్ట్ చేయవచ్చు.

### సంబంధిత crate

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): NAT రకాలు మరియు స్ట్రేడ్.
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl): కంట్రోల్ మెసేజ్లు మరియు సిగ్నలింగ్ చానెల్.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): లింక్ మరియు చిరునామా అబ్‌స్ట్రాక్షన్.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：వాస్తవ సాకెట్ హోస్ట్.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim)：నిర్ణయాత్మక హోస్ట్ మరియు NAT అనుకరణ.
