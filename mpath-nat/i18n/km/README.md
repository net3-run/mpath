# ការបែងចែកប្រការ NAT និង ការ encode/decode STUN

`mpath-nat` គឺជាបណ្ណាល័យកំណត់ NAT គ្មាន I/O៖ រៀបចំអាសយ៌តដែលបាន mapping ពី STUN probe ទៅជា 9 ប្រការ NAT ហើយកំណត់តាម port offset ថា symmetric NAT អាចព្យាករណ៍បានឬផ្ទាល់ ឬអាច hole punch ផ្ទាល់បាន។

crate តែមួយនេះក៏ផ្តល់នូវការ encode/decode STUN Binding packet តាម RFC 5389 ការ parse សារ port mapping របស់ NAT-PMP និង PCP ព្រមទាំងការគណនា EWMA និង hedge latency សម្រាប់ concurrent probe ដែលប្រើឡើងវិញ។

## ការប្រើប្រាស់ និង ចន្តកម្ម

```rust
//! បង្ហាញពីការ encode/decode STUN Binding packet និង ការបែងចែកប្រការ NAT។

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

  // encode អ័ត្ថបទ និង អានត្រឡាវិញ ប្រាកដភាពថា FINGERPRINT និង ដែនដូចគ្នា
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // បង្កើតការឆ្លើយមាន mapping address ហើយ decode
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

  // ប្រើលទ្ធផលសង្កេតកំណត់ប្រការ NAT៖ mapping មិនផ្លាស់ ហើយមិនទទួលការឆ្លើយ change IP/change port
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

មើលកូដពេញនៅ [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs)។

### `NatType`

Enum មាន 9 តម្លៃ ស្របតាម RFC 5780 និង symmetric NAT ដែលមាន predictable stride៖

- `OpenInternet`៖ អាសយ៌ត public IP របស់ម៉ាស៊ីន និង mapping address ដូចគ្នា។
- `NoPat`៖ public IP ប៉ុន្តែ port ត្រូវបាន rewrite 1:1។
- `FullCone`、`Restricted`、`PortRestricted`៖ cone NAT ដែល mapping មិនអាស្រ័យលើ endpoint ខ្លាពុលគ្នានៅលក្ខណៈ inbound filter។
- `Symmetric`៖ mapping port ផ្លាស់តាម target address ការផ្លាស់មិនអាចព្យាករណ៍បាន។
- `SymUdpFirewall`៖ អនុញ្ញាតតែ target ដែលមាន outbound record រួច រីឯ mapping ខ្លួនឯងមិនផ្លាស់ប្តូរតាម target។
- `SymmetricEasyInc`、`SymmetricEasyDec`៖ port បន្ថែមតាម stride ថេរវិជ្ជមាន/អវិជ្ជមាន អាចព្យាករណ៍បាន និង ប្រើសម្រាប់ port spray។

ជំនួយកំណត់៖ `is_open`、`is_cone`、`is_easy_sym`、`is_symmetric`។ ការ serialize ប្រើ `as_u8` / `from_u8` បំពេញ `Encode` / `Decode`។

### `NatClassifier`

`NatProbeInput` ទទួលសង្កេតដើមពេញសម្រាប់ probe ម្តង៖

- `local_addr`៖ អាសយ៌ត local bind។
- `mapped_primary`៖ អាសយ៌តខាងក្រៅដែល STUN endpoint មុខបានរាយការណ៍។
- `mapped_other`៖ mapping ដែលបានសំណើពី STUN endpoint ទីពីរ តាម local socket ដូចគ្នា។
- `mapped_stun_li`៖ STUN mapping ឯករាជ្យច្រើន តាមលំដាប់ query។
- `recv_change_ip_port`、`recv_change_port`៖ RFC 5780 change IP/change port response ត្រឡប់មក បានទទួលដែរឬផ្ទាល់។
- `port_sample_li`៖ mapping port ពីការ bind ជាលំដាប់ច្រើន ប្រើសម្រាប់ inference stride។

`NatClassifier::classify(&input)` ត្រឡប់ `NatReport { nat, mapped, stride }`។ `stride` ជា port stride ដែលបាន inference ក្នុងករណីមិនអាច inference បាន មានតម្លៃ 0។

### កញ្ចប់ STUN

`StunReq` តំណាង Binding Request ដែនមាន `tx_id` 12 ប៊ុីត `change_ip` `change_port` និង `add_fingerprint`។ `encode_to(&mut buf)` សរសេរកញ្ចប់ និង ត្រឡប់ length ចំណែក `decode_from(pkt)` ពិនិត្យ magic cookie និង FINGERPRINT។ `StunResp` ផ្ទៀង `mapped` និង `other` ជា optional endpoint ចំនួន 2 ចន្តកម្ម encode/decode ដូចគ្នា។

### Port mapping

- `MapRequest` + `MapProtocol`៖ `encode_natpmp` បង្កើត NAT-PMP request `encode_pcp` បង្កើត PCP request។
- `decode_natpmp_map` / `decode_pcp_map`៖ parse response ទទួលបាន `MapLease` ឬ `PcpMapResponse`។
- `renew_after_sec`៖ ផ្តល់ពេលវេលា renew តាម lease period។

### ការប៉ាន់ស្មាន latency

`EwmaRtt` ប្រើ `record_ok(rtt_us)` fold sample ជោគជ័យ (alpha ជា 1/4) `record_fail(now_ns)` exponential backoff ចូល cooldown ចំណែក `in_cooldown` សួរថានៅក្នុង cooldown ឬផ្ទាល់។

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` យក p75 របស់ RTT គុណ 1.5 កំណត់ក្នុង range ដែលបានផ្តល់ ប្រើជា hedge delay សម្រាប់ concurrent request គ្មាន sample ត្រឡប់ `fallback`។

### Crate ពាក់ព័ន្ធ

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec)៖ អាន/សរសេរ binary និង `Encode` / `Decode`។
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)៖ ប្រើលទ្ធផលបែងចែកជ្រើសរើស hole punch ដំណាក់។
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim)៖ ស៊ីមម៉ូក NAT gateway 9 state។
