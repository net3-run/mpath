# NAT ଆଚରଣ ଶ୍ରେଣୀକରଣ ଓ STUN ଏନ୍‌କୋଡିଂ/ଡିକୋଡିଂ

`mpath-nat` ହେଉଛି I/O ବିହୀନ NAT ନିର୍ଣ୍ଣୟ ଲାଇବ୍ରେରି: ଏହା STUN ଅନୁସନ୍ଧାନରୁ ମିଳିଥିବା ମ୍ୟାପ୍ ଠିକଣାକୁ 9 ପ୍ରକାର NAT ଆଚରଣରେ ସଂଗଠିତ କରେ ଏବଂ ପୋର୍ଟ ଅଫସେଟ୍ ଆଧାରରେ ସିମେଟ୍ରିକ୍ NAT ପୂର୍ବାନୁମେୟ କି ନୁହେଁ ଓ ସିଧାସଳଖ ପୋର୍ଟ ମାପିଂ କରାଯାଇପାରିବ କି ନାହିଁ ତାହା ନିର୍ଣ୍ଣୟ କରେ।

ଏହି କ୍ରେଟ୍‌ରେ RFC 5389 STUN ବାଇଣ୍ଡିଂ ପେକେଟ୍‌ର ଏନ୍‌କୋଡିଂ/ଡିକୋଡିଂ, NAT-PMP ଓ PCP ପୋର୍ଟ ମାପିଂ ପେକେଟ୍‌ର ପାର୍ସିଂ, ଏବଂ ସମକାଳୀନ ଅନୁସନ୍ଧାନଗୁଡ଼ିକ ପାଇଁ ପୁନଃବ୍ୟବହାରଯୋଗ୍ୟ EWMA ଓ ହେଜ୍ ଡିଲେ ପରିକଳନା ମଧ୍ୟ ଉପଲବ୍ଧ।

## ବ୍ୟବହାର ଓ ଇଣ୍ଟରଫେସ୍

```rust
//! STUN ବାଇଣ୍ଡିଂ ପେକେଟ୍‌ର ଏନ୍‌କୋଡିଂ/ଡିକୋଡିଂ ଏବଂ NAT ଆଚରଣ ଶ୍ରେଣୀକରଣର ଉଦାହରଣ।

use std::{error::Error, net::SocketAddr};

use mpath_nat::{NatClassifier, NatProbeInput, NatType, StunReq, StunResp};

fn main() -> Result<(), Box<dyn Error>> {
  let tx_id = [7u8; 12];
  let req = StunReq {
    tx_id,
    change_ip: true,
    change_port: false,
    add_fingerprint: true,
  };

  // ଅନୁରୋଧକୁ ଏନ୍‌କୋଡ୍ କରି ପୁନଃପଢ଼ନ୍ତୁ ଏବଂ FINGERPRINT ଓ ଫିଲ୍ଡଗୁଡ଼ିକ ସଙ୍ଗତ କି ନାହିଁ ଯାଞ୍ଚ କରନ୍ତୁ
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // ମ୍ୟାପ୍ ଠିକଣା ଧାରଣ କରୁଥିବା ପ୍ରତିକ୍ରିୟା ତିଆରି କରି ଡିକୋଡ୍ କରନ୍ତୁ
  let mapped: SocketAddr = "203.0.113.10:41000".parse()?;
  let resp = StunResp {
    tx_id,
    mapped: Some(mapped),
    other: None,
    add_fingerprint: true,
  };
  let rlen = resp.encode_to(&mut raw)?;
  let got = StunResp::decode_from(&raw[..rlen])?;
  assert_eq!(got.mapped, Some(mapped));

  // ପର୍ଯ୍ୟବେକ୍ଷଣ ଫଳାଫଳ ଆଧାରରେ NAT ଆଚରଣ ନିର୍ଣ୍ଣୟ କରନ୍ତୁ: ମ୍ୟାପ୍ ଅପରିବର୍ତ୍ତିତ ରହିଛି ଏବଂ IP/ପୋର୍ଟ ପରିବର୍ତ୍ତନ ସମ୍ବନ୍ଧୀୟ କୌଣସି ପ୍ରତିକ୍ରିୟା ମିଳିନାହିଁ
  let report = NatClassifier::classify(&NatProbeInput {
    local_addr: Some("192.168.1.2:5000".parse()?),
    mapped_primary: Some(mapped),
    mapped_other: Some(mapped),
    ..Default::default()
  });
  println!("{:?} stride={}", report.nat, report.stride);
  assert_eq!(report.nat, NatType::PortRestricted);
  Ok(())
}
```

ସମ୍ପୂର୍ଣ୍ଣ କୋଡ୍ ପାଇଁ [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs) ଦେଖନ୍ତୁ।

### `NatType`

RFC 5780 ଓ ପୂର୍ବାନୁମେୟ ପଦକ୍ଷେପ ଥିବା ସିମେଟ୍ରିକ୍ NAT ସହ ସମନ୍ୱିତ 9ଟି ମୂଲ୍ୟର ଏନ୍‌ମ୍ୟୁମ୍:

- `OpenInternet`: ସ୍ଥାନୀୟ ସାର୍ବଜନୀନ ଠିକଣା ଓ ମ୍ୟାପ୍ ଠିକଣା ସମାନ।
- `NoPat`: ସାର୍ବଜନୀନ IP, କିନ୍ତୁ ପୋର୍ଟକୁ 1:1 ଭାବେ ପରିବର୍ତ୍ତନ କରାଯାଇଛି।
- `FullCone`, `Restricted`, `PortRestricted`: ଏଣ୍ଡପଏଣ୍ଟ-ସ୍ୱାଧୀନ ମ୍ୟାପିଂ ଥିବା କୋନ୍‌ NAT; ଏଗୁଡ଼ିକର ପାର୍ଥକ୍ୟ ଇନ୍‌ବାଉଣ୍ଡ ଫିଲ୍ଟରିଂ ସର୍ତ୍ତରେ।
- `Symmetric`: ମ୍ୟାପ୍ ପୋର୍ଟ ଲକ୍ଷ୍ୟ ଠିକଣା ସହ ବଦଳେ ଏବଂ ଅଫସେଟ୍ ପୂର୍ବାନୁମେୟ ନୁହେଁ।
- `SymUdpFirewall`: କେବଳ ପୂର୍ବରୁ ଥିବା ଆଉଟ୍‌ବାଉଣ୍ଡ ରେକର୍ଡ ଥିବା ଲକ୍ଷ୍ୟକୁ ଅନୁମତି ଦିଏ; ମ୍ୟାପ୍ ନିଜେ ଲକ୍ଷ୍ୟ ସହ ବଦଳେ ନାହିଁ।
- `SymmetricEasyInc`, `SymmetricEasyDec`: ପୋର୍ଟ ଏକ ନିର୍ଦ୍ଧାରିତ ଧନାତ୍ମକ/ଋଣାତ୍ମକ ପଦକ୍ଷେପରେ ବଢ଼େ; ଏହା ପୂର୍ବାନୁମେୟ ଏବଂ ପୋର୍ଟ ସ୍ପ୍ରେଇଂ ପାଇଁ ବ୍ୟବହାର କରାଯାଇପାରେ।

ନିର୍ଣ୍ଣୟ ସହାୟକ: `is_open`, `is_cone`, `is_easy_sym`, `is_symmetric`। ସିରିଆଲାଇଜେସନ୍ ପାଇଁ `as_u8` / `from_u8` ଏବଂ `Encode` / `Decode` ଲାଗୁ କରାଯାଇଛି।

### `NatClassifier`

`NatProbeInput` ଏକ ଅନୁସନ୍ଧାନର ସମସ୍ତ ମୂଳ ପର୍ଯ୍ୟବେକ୍ଷଣ ଗ୍ରହଣ କରେ:

- `local_addr`: ସ୍ଥାନୀୟ ବାଇଣ୍ଡିଂ ଠିକଣା।
- `mapped_primary`: ମୁଖ୍ୟ STUN ଏଣ୍ଡପଏଣ୍ଟ ଦ୍ୱାରା ରିପୋର୍ଟ କରାଯାଇଥିବା ବାହ୍ୟ ଠିକଣା।
- `mapped_other`: ସେହି ସ୍ଥାନୀୟ socketରୁ ଦ୍ୱିତୀୟ STUN ଏଣ୍ଡପଏଣ୍ଟକୁ ଅନୁରୋଧ କରି ମିଳିଥିବା ମ୍ୟାପ୍।
- `mapped_stun_li`: ପଚରାଚାଲା କ୍ରମ ଅନୁସାରେ ରେକର୍ଡ କରାଯାଇଥିବା ଅନେକ ସ୍ୱାଧୀନ STUN ମ୍ୟାପ୍।
- `recv_change_ip_port`, `recv_change_port`: RFC 5780ର IP ବଦଳାଇବା/ପୋର୍ଟ ବଦଳାଇବା ପ୍ରତିକ୍ରିୟା ପ୍ୟାକେଟ୍ ପହଞ୍ଚିଛି କି ନାହିଁ।
- `port_sample_li`: କ୍ରମାଗତ ଭାବେ ଅନେକଥର ବାଇଣ୍ଡିଂ କରି ମିଳିଥିବା ମ୍ୟାପ୍ ପୋର୍ଟଗୁଡ଼ିକ; ପଦକ୍ଷେପ ଅନୁମାନ କରିବା ପାଇଁ ବ୍ୟବହୃତ।

`NatClassifier::classify(&input)` ଏକ `NatReport { nat, mapped, stride }` ଫେରାଏ। `stride` ହେଉଛି ଅନୁମାନିତ ପୋର୍ଟ ପଦକ୍ଷେପ; ଅନୁମାନ କରାଯାଇପାରିଲେ ନାହିଁ ଏହା 0 ହୁଏ।

### STUN ପେକେଟ୍

`StunReq` ଏକ Binding Requestକୁ ସୂଚାଏ; ଏହାର ଫିଲ୍ଡଗୁଡ଼ିକ ହେଉଛି 12-ବାଇଟ୍ `tx_id`, `change_ip`, `change_port` ଏବଂ `add_fingerprint`। `encode_to(&mut buf)` ପେକେଟ୍‌ରେ ଲେଖେ ଏବଂ ଦୈର୍ଘ୍ୟ ଫେରାଏ; `decode_from(pkt)` magic cookie ଓ FINGERPRINT ଯାଞ୍ଚ କରେ। `StunResp`ରେ `mapped` ଓ `other` ନାମକ ଦୁଇଟି ବୈକଳ୍ପିକ ଏଣ୍ଡପଏଣ୍ଟ ଥାଏ ଏବଂ ଏହାର ଏନ୍‌କୋଡିଂ/ଡିକୋଡିଂ ଇଣ୍ଟରଫେସ୍ ମଧ୍ୟ ସମାନ।

### ପୋର୍ଟ ମାପିଂ

- `MapRequest` + `MapProtocol`: `encode_natpmp` NAT-PMP ଅନୁରୋଧ ତିଆରି କରେ, `encode_pcp` PCP ଅନୁରୋଧ ତିଆରି କରେ।
- `decode_natpmp_map` / `decode_pcp_map`: ପ୍ରତିକ୍ରିୟାକୁ ପାର୍ସ କରି `MapLease` କିମ୍ବା `PcpMapResponse` ପାଏ।
- `renew_after_sec`: ଲିଜ୍ ଅବଧି ଆଧାରରେ ପୁନର୍ନବୀକରଣ ସମୟ ଦିଏ।

### ଡିଲେ ଆକଳନ

`EwmaRtt` ସଫଳ ନମୁନାଗୁଡ଼ିକୁ `record_ok(rtt_us)` ଦ୍ୱାରା ସଂକ୍ଷିପ୍ତ କରେ (alpha 1/4), `record_fail(now_ns)` ଏକ୍ସପୋନେନ୍ସିଆଲ୍ ରିଟ୍ରିଟ୍ କରି କୁଲ୍‌ଡାଉନ୍‌ରେ ପ୍ରବେଶ କରାଏ, ଏବଂ `in_cooldown` ଏବେ ମଧ୍ୟ କୁଲ୍‌ଡାଉନ୍‌ରେ ଅଛି କି ନାହିଁ ଯାଞ୍ଚ କରେ।

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` RTTର p75କୁ 1.5ରେ ଗୁଣ କରି ନିର୍ଦ୍ଦିଷ୍ଟ ପରିସର ମଧ୍ୟରେ ରଖେ ଏବଂ ସମକାଳୀନ ଅନୁରୋଧଗୁଡ଼ିକ ପାଇଁ ହେଜ୍ ଡିଲେ ଭାବେ ବ୍ୟବହାର କରେ; କୌଣସି ନମୁନା ନଥିଲେ `fallback` ଫେରାଏ।

### ସମ୍ପୃକ୍ତ କ୍ରେଟ୍

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec): ବାଇନାରି ପଢ଼ାଲେଖା ଏବଂ `Encode` / `Decode`।
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): ଶ୍ରେଣୀକରଣ ଫଳାଫଳ ବ୍ୟବହାର କରି ପୋର୍ଟ ମାପିଂ ରଣନୀତି ଚୟନ କରେ।
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): 9-ଅବସ୍ଥାବିଶିଷ୍ଟ NAT ଗେଟୱେକୁ ଅନୁକରଣ କରେ।
