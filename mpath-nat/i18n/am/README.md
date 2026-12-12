# NAT ስነ-ምግባር ክፍፍል እና የ STUN ግጥም/ፍታ

`mpath-nat` ምንኩሻ I/O ያልባ የ NAT ውሳነ ቤታርያ ነው፡ በ STUN ፍትሐት ከተገኙ የማጣመር አድሮሶችን ወደ 9 ዓይነት የ NAT ስነ-ምግባሮች ይገብራል፣ የፖርት ለውጥን በመጠን ሲሜትሪክ NAT ሊገመት ይችላል ሲሆን ቀጥታ ጥገት ሊደረግ ይቻላል ወይንኛ ይወስናል።

ተመሳሳይ crate የ RFC 5389 STUN መያዝ ግጥም/ፍታ፣ NAT-PMP ከ PCP የፖርት ማጣመር መጋገሪያ ሙሳሪ፣ እና ለተባበሩ ፍትሐቶች ደጋፎ የ EWMA ከ የኮንፍላት ጊዜ ስሌትን ይሰጣል።

## መጠቀም እና መገኛ

```rust
//! የ STUN መያዝ ግጥም/ፍታ እና የ NAT ስነ-ምግባር ክፍፍል ለላምሳ።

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

  // ጥያቄን ግጥም አድርጎ ወደስ ምሳው ለማረጋገጠ FINGERPRINT ከ መስኮች አንድነት
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // የማጣመር አድሮስ ያለው መልስ ይገንባ እና ፍታውን ይሳሰባ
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

  // በተባበሩ ውጤቶች የ NAT ስነ-ምግባር ይወሰን፡ ማጣመር ሳይለወጥ እና የ IP/ፖርት ለውጥ መልስ ሳይገኝ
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

ሙሉ ኮድ በ [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs) ውስጥ ይገኛል።

### `NatType`

9 ዋጋዎች ያሉት ውጣት፣ ከ RFC 5780 ሲሜትሪክ NAT እና ከግምት ውጥይት ጋር የተጣጣፈ፡

- `OpenInternet`፡ የአካባቢው ሴባ አድሮስ ከማጣመር አድሮስ አንድ ነው።
- `NoPat`፡ ሴባ IP፣ ነገር ግን ፖርቱ 1:1 ወደፈላ ይቀያየራል።
- `FullCone`፣ `Restricted`፣ `PortRestricted`፡ ገንኙን ያልተገደበ የክፍት አጥቢ NAT፣ ልዩነታቸው በግቤት ማገጫ ሁኔታዎች ነው።
- `Symmetric`፡ የማጣመር ፖርት በግቤት አድሮስ ይቀያየራል፣ ለውጡ ግምት ማድረግ አይቻልም።
- `SymUdpFirewall`፡ የያዘ የወጪ ማዕድ ጊዜ ብቻ ለግቤት ይፈቅዳል፣ ማጣመሩ ራሱ በግቤት አይለወጥም።
- `SymmetricEasyInc`፣ `SymmetricEasyDec`፡ ፖርቶች በንጹህ ጎን/ጨስ ወርቅ ይጨምራሉ፣ ግምት ማድረግ እና ለፖርት ማዳቀል ይቻላል።

ውሳነ ድጋፍ፡ `is_open`፣ `is_cone`፣ `is_easy_sym`፣ `is_symmetric`። ማጣጣጥ `as_u8` / `from_u8` ይጠቀማል፣ `Encode` / `Decode` ያሳደገ።

### `NatClassifier`

`NatProbeInput` የአንድ ፍትሐት ሁሉንም መጀመሪያ ለማመልከቻ ይቀበላል፡

- `local_addr`፡ የካብን አድሮስ።
- `mapped_primary`፡ ቀዳሚ STUN ነጠብጣብ የሰጠው ውጭ አድሮስ።
- `mapped_other`፡ ተመሳሳይ ካብን socket ከሁለተኛ STUN ነጠብጣብ ያገኘ ማጣመር።
- `mapped_stun_li`፡ በጥያቄ ዛግ ሰንዶ ገጸው ተለዋዋጭ STUN ማጣመሮች።
- `recv_change_ip_port`፣ `recv_change_port`፡ RFC 5780 የ IP/ፖርት ለውጥ መልስ ከተላክ ነው።
- `port_sample_li`፡ ተከታታይ አጣመሮች የተገኙ ማጣመር ፖርቶች፣ ለወርቅ ስሌት ይጠቀማሉ።

`NatClassifier::classify(&input)` `NatReport { nat, mapped, stride }` ይመልሳል። `stride` የተገመተ የፖርት ወርቅ ነው፤ ሊገመት ካልቻለ 0 ይሆናል።

### STUN መጋገሪያ

`StunReq` መያዝ ጥያቄን ይወክላል፣ መስኮቹ 12 ባይት `tx_id`፣ `change_ip`፣ `change_port` ከ `add_fingerprint` ናቸው። `encode_to(&mut buf)` መጋገሪያውን ይጽራል ረጅምን ይመልሳል፣ `decode_from(pkt)` ማጭኒክ ዩኪ እና FINGERPRINT ያረጋግጣል። `StunResp` `mapped` ከ `other` ሁለት ማረጋገጫ ነጠብጣቦችን ይሸፍናል፣ ግጥም/ፍታ መገኛ ተመሳሳይ ነው።

### የፖርት ማጣመር

- `MapRequest` + `MapProtocol`፡ `encode_natpmp` NAT-PMP ጥያቄ ይፍጠራል፣ `encode_pcp` PCP ጥያቄ ይፍጠራል።
- `decode_natpmp_map` / `decode_pcp_map`፡ መልስን ያሳራፍታል፣ `MapLease` ወይም `PcpMapResponse` ያገኛል።
- `renew_after_sec`፡ በመጠቀም ጊዜ ላይ የሰሪያ ይሰጣል።

### የጊዜ ግምት

`EwmaRtt` `record_ok(rtt_us)` ስካላ ሁኔታ ይጠቀማል (alpha 1/4)፣ `record_fail(now_ns)` ኤክስፖነንሻል ማቅለል ወደ ቅላጥ ይከተላል፣ `in_cooldown` ቅላጥ ውስጥ መሆን ይጠይቃል።

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` የ RTT p75ን በ 1.5 ያባዛል፣ በተሰጠ ክፍተት ውስጥ ይጠቅላል፣ ለተባበሩ ጥያቄዎች የኮንፍላት ጊዜ ለማድረግ ይጠቀማል፤ ሳምፕል ከሌለ `fallback` ይመልሳል።

### ተዛማጅ crate

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec)፡ የባይቲ ግጥም/ፍታ ከ `Encode` / `Decode`።
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)፡ ክፍፍል ውጤትን ጥገት ስእል ወሳኝ ለመጠቀም።
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim)፡ 9-ሁኔታ NAT ግርጌ ይሰራል።
