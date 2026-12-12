# ରନଟାଇମ୍-ଅନିଭିକ୍ NAT ହୋଲ୍ ପାଚିଂ ସମନ୍ୱୟ

`mpath-punch` NAT ପରେ ଦୁଇଟି ପଥ ଖୋଲିବାକୁ ଦାୟୀ: ଉଭୟ ପାର୍ଟିଙ୍କ NAT ପ୍ରକାର ଓ କ୍ୟାଣ୍ଡିଡେଟ୍ ଲେବଣ୍ସ ଅଦଳବଦଳ କରିବା, ସିଧାସଳ୍ଖ, କୋନ୍, ସିମେଟ୍ରିକ୍ କିମ୍ବା ରିଲେଇ ଷ୍ଟ୍ରାଟେଜୀ ଚୟନ କରିବା, ଏବଂ ପ୍ରୋବ ସଫଳ ହେଲେ ସିଧାସଳ୍ଖ ସେସନ୍‌କୁ ଦେବା ଯୋଗ୍ୟ ଲିଙ୍କ୍ ହସ୍ତାନ୍ତର କରିବା; UDP ଅଲଭେଲେବଲ୍ ନଥିଲେ TCP ସିମୁଲ୍ଟାନିଅସ୍ ଅପନ ବ୍ୟବହାର କରାଯାଇପାରେ।

କ୍ରେଟ୍ ନିଜେ କୌଣସି ସକେଟ୍ କିମ୍ବା କ୍ଲକ୍‌ ସ୍ପର୍ଶ କରେ ନାହିଁ, ସମସ୍ତ I/O `PunchHost` ମାଧ୍ୟମରେ ଓ ସମସ୍ତ ସିଗ୍ନାଲିଂ `PunchSignal` ମାଧ୍ୟମରେ ଇନଜେକ୍ଟ ହୁଏ, ତେଣୁ ସେହି ଷ୍ଟ୍ରାଟେଜୀ ବାସ୍ତବ `hio` ରନଟାଇମ୍‌ରେ [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) ଉପରେ ଓ ନିର୍ଦ୍ଦିଷ୍ଟକରୀ ସିମୁଲେଟର [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim) ମଧ୍ୟରେ ଚଲାଯାଇପାରେ।

## ବ୍ୟବହାର ଓ ଇଣ୍ଟରଫେସ

```rust
//! ଉଭୟ ପାର୍ଟିଙ୍କ NAT ପ୍ରକାର ଅନୁସାରେ ହୋଲ୍ ପାଚିଂ ଷ୍ଟ୍ରାଟେଜୀ ଚୟନ କରିବା ଓ ପ୍ରୋବ ପ୍ୟାକେଟ୍ ଯାଞ୍ଚ କରିବାର ଦେମୋ।

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // କୋନ୍ NAT ପ୍ରେଡିକ୍ଟେବଲ୍ ସିମେଟ୍ରିକ୍ NAT ପାଇଁ ସିମେଟ୍ରିକ୍-ପାର୍ଟ ପୋର୍ଟ ପ୍ରେଡିକ୍ସନ ବ୍ୟବହାର କରେ
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // ପ୍ରୋବ ପ୍ୟାକେଟ୍ ୩୨ ବାଇଟ୍ ଫିକ୍ସଡ୍, ମାଜିକ ଓ CRC32 ଚେକ୍ସମ୍ ସହିତ
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // ପ୍ରତିଦ୍ୱନ୍ଦୀ ନିଜ ନୋନ୍ସ ସହିତ Pong ଉତ୍ତର ଦିଏ
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

ପୂର୍ଣ୍ଣ କୋଡ୍ [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs) ଦେଖନ୍ତୁ।

### ଷ୍ଟ୍ରାଟେଜୀ ଚୟନ

`select_punch_method(local, remote)` ଉଭୟ ପାର୍ଟିଙ୍କ `NatType` କୁ `UdpNatClass` (`Open`, `Cone`, `EasySym`, `HardSym`, `Unknown`) ରେ fold କରେ, ତା'ପରେ ଡିସିଜନ୍ ଟେବୁଲ୍ ଦେଖି `PunchMethod` ପାଏ:

- `Direct`: ଉଭୟ ପାର୍ଟି ପବ୍ଲିକ୍ ନେଟୱର୍କରେ, ସିଧାସଳ୍ଖ କଣେକ୍ଟ।
- `Cone`: ଯେକୌଣସି ଏକ ପାର୍ଟି ଓପନ୍ କିମ୍ବା ଉଭୟ କୋନ୍।
- `SymToCone`: କୋନ୍ ଓ ସିମେଟ୍ରିକ୍ କମ୍ବିନେସନ୍।
- `BothEasySym`: ଉଭୟ ପାର୍ଟି ପ୍ରେଡିକ୍ଟେବଲ୍-ଷ୍ଟ୍ରାଇଡ୍ ସିମେଟ୍ରିକ୍ NAT।
- `TcpSimOpen`: କଲର୍ UDP ପଥ ଅଲଭେଲେବଲ୍ ନଥିଲେ `TcpPuncher` ଅଲଟରନେଟିଭ୍‌ ଭାବରେ ବ୍ୟବହାର କରେ, ଡିସିଜନ୍ ଟେବୁଲ୍ ଏହାକୁ ରେଟର୍ନ କରେ ନାହିଁ।
- `RelayOnly`: ଯେକୌଣସି ପାର୍ଟି ଅଜଣା କିମ୍ବା ହାର୍ଡ ସିମେଟ୍ରିକ୍, କେବଳ ରିଲେଇ ଦେଇ ଚାଲେ।

### `PunchProfile` ଓ କ୍ୟାଣ୍ଡିଡେଟ୍ ଲେବଣ୍ସ

`PunchProfile` ରେ `nat`, ପ୍ରେଡିକ୍ସନ୍ ଷ୍ଟ୍ରାଇଡ୍ `stride`, କଣଫ୍ଲିକ୍ଟ ଆଡ୍ଜୁଡିକେସନ୍ ପାଇଁ `nonce`, ଓ ସର୍ବାଧିକ `MAX_CANDIDATE_CNT` ସଂଖ୍ୟକ `Candidate` ଥାଏ। `Candidate` ହେଉଛି `LinkAddr`, ପ୍ରାୟୋରିଟି ଓ ରିଫ୍ଲେକ୍ସନ୍ ଲେବଣ୍ସ ଥିବା କି ନାହିଁ। `Encode` / `Decode` ପରିବର୍ତ୍ତନ କରେ, ସିଧାସଳ୍ଖ କଣ୍ଟ୍ରୋଲ୍ ମେସେଜ୍ ପେଲୋଡ୍‌ରେ ରଖାଯାଇପାରେ।

### `PunchPacket`

୩୨ ବାଇଟ୍ ଫିକ୍ସଡ୍ ପ୍ରୋବ ପ୍ୟାକେଟ୍, ମାଜିକ ଓ ଭର୍ସନ୍ ପରେ ଯଥାକ୍ରମେ `kind` (`Ping` / `Pong`), `flag`, `session_token`, `sender_nonce`, `seq`, ଶେଷ ୪ ବାଇଟ୍ CRC32।

- `ping(session_token, sender_nonce, seq)` ପ୍ରୋବ ଗେନେରେଟ୍ କରେ।
- `pong(local_nonce)` ଉତ୍ତର ଗେନେରେଟ୍ କରେ।
- `encode_to(buf)` ଲେଖେ ଓ ଲେଞ୍ଗ୍ଥ ରେଟର୍ନ କରେ।
- `decode_verify(pkt)` ଲେଞ୍ଗ୍ଥ, ମାଜିକ, ଭର୍ସନ୍ ଓ CRC32 ଯାଞ୍ଚ କରେ।

### `PunchCoordinator`

ହୋଲ୍ ପାଚିଂର ସମ୍ପୂର୍ଣ୍ଣ ଫ୍ଲୋ:

- `negotiate(signal, local, req_id)` ଦ୍ୱାରା `PunchProfile` ଅଦଳବଦଳ ହୁଏ, `nonce` ଆକାର ଅନୁସାରେ `GlareRole` ନିର୍ଦ୍ଧାରît ହୁଏ, ଓ ରିମୋଟ୍ ପ୍ରୋଫାଇଲ୍, ଚୟିତ ମେଥଡ୍ ଓ ରୋଲ୍ ରେଟର୍ନ ହୁଏ।
- `run_strategy(peer_key, role, ctx, strategy)` ବ୍ୟାକ୍‌ଅଫ୍, ବ୍ଲାକ୍‌ଲିଷ୍ଟ ଓ ସିମେଟ୍ରିକ୍ ହୋଲ୍ ପାଚିଂ ମ୍ୟୁଚୁଆଲ୍-ଏକ୍ସକ୍ଲୁସିଅନ୍ ଲକ୍‌ର ସୁରକ୍ଷାରେ ଷ୍ଟ୍ରାଟେଜୀ ଚଲାଏ, `Vec<PunchedPath>` ରେଟର୍ନ କରେ।

`resolve_glare` ହେଉଛି ଡିଟର୍ମିନିଷ୍ଟିକ୍ ସିମୁଲ୍ଟାନିଅସ୍-ଇନିସିଏସନ୍ ଆଡ୍ଜୁଡିକେସନ୍। `PunchBackoff` ଫେଲ୍ କାଉଣ୍ଟ ଅନୁସାରେ ଇକ୍ସପୋନେନ୍ସିଆଲ୍ ବ୍ୟାକ୍‌ଅଫ୍ କରେ, `PunchBlacklist` କନସିକ୍ୟୁଟିଭ୍ ଫେଲ୍ୟୁର ପରେ ଅରାକେବେ ପର୍ଯ୍ୟନ୍ତ ପିୟରକୁ ବ୍ଲାକ୍ କରେ, `SymPunchLock` ନିଶ୍ଚିତ କରେ ଯେ ଏକ ସମୟରେ କେବଳ ଗୋଟିଏ ହେଭିୱେଟ୍ ସିମେଟ୍ରିକ୍ ହୋଲ୍ ପାଚିଂ ଚାଲୁଛି।

### ଭିଟ୍ରିନ୍ ଷ୍ଟ୍ରାଟେଜୀ

- `ConePuncher`: କ୍ୟାଣ୍ଡିଡେଟ୍ ଲେବଣ୍ସ ଅଦଳବଦଳ ପରେ ଦ୍ୱିମୁଖୀ ପ୍ରୋବ ବୋଲେ, କୋନ୍ NAT ପାଇଁ ଉପଯୋଗୀ।
- `SymPuncher`: `sym_to_cone()` କୋନ୍-ବିପରୀତ ସିମେଟ୍ରିକ୍ ପାଇଁ, `both_easy_sym()` ଉଭୟ ପ୍ରେଡିକ୍ଟେବଲ୍ ସିମେଟ୍ରିକ୍ ପାଇଁ; ଆନ୍ତଃରୀକ୍ ଭାବରେ `PortSpray` ପ୍ରେଡିକ୍ଟେଡ୍ ପୋର୍ଟର ନିକଟରେ ସ୍ପ୍ରେ କରେ।
- `TcpPuncher`: ସମାନ ଲୋକାଲ୍ ପୋର୍ଟ ବ୍ୟବହାର କରି TCP ସିମୁଲ୍ଟାନିଅସ୍ ଅପନ କରି କଣେକ୍ସନ୍ ଭେରିଫାଇ କରେ।

ଏସବୁ `PunchStrategy` ପରିବର୍ତ୍ତନ କରେ, `method`, `signal_range`, `initiate` ଓ `respond` ପ୍ରଦାନ କରେ, ଯାହାକୁ `PunchCoordinator` କଲ କରେ।

### `PunchHost` ଓ `PunchSignal`

`PunchHost` I/O ଓ କ୍ଲକ୍‌କୁ ଏବଷ୍ଟ୍ରାକ୍ଟ୍ କରେ: ବଫର ଆଲୋକେସନ୍/ରିସାଇକଲିଂ, UDP ବାନ୍ଡିଂ, ପୋର୍ଟ ପୁଲ୍ ବାନ୍ଡିଂ, TCP ସିମୁଲ୍ଟାନିଅସ୍ ଅପନ, ସ୍ଲିପ୍, ବର୍ତ୍ତମାନ ସମୟ, ରିଫ୍ଲେକ୍ସନ୍ ଲେବଣ୍ସ ଓ TTL ସେଟିଂ। ବାସ୍ତବ ଆଉଫିମେସନ୍ `mpath-hio` ର `HioPunchHost` ଓ `ObfsPunchHost` ରେ, ସିମୁଲେସନ୍ ଆଉଫିମେସନ୍ `SimPunchHost` ରେ।

`PunchSignal` କେବଳ `ControlMsg` ପଠାଇବା ଓ ପାଇବା ଚାହାଏ। `CtlPunchSignal` କୌଣସି `mpath_ctl::ControlChannel` କୁ ସିଗ୍ନାଲିଂ ଚାନେଲ୍ ଭାବରେ ଏଡାପ୍ଟ୍ କରେ।

### ସମ୍ବନ୍ଧିତ କ୍ରେଟ୍

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): NAT ପ୍ରକାର ଓ ଷ୍ଟ୍ରାଇଡ୍।
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl): କଣ୍ଟ୍ରୋଲ୍ ମେସେଜ୍ ଓ ସିଗ୍ନାଲିଂ ଚାନେଲ୍।
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): ଲିଙ୍କ୍ ଓ ଲେବଣ୍ସ ଏବଷ୍ଟ୍ରାକ୍ସନ୍।
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：ପ୍ରକୃତ socket ହୋଷ୍ଟ।
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim)：ନିର୍ଦ୍ଧାରଣାତ୍ମକ ହୋଷ୍ଟ ଓ NAT ସିମୁଲେସନ୍।
