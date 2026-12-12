# Klasipikasyon ng Gawi ng NAT at Pag-encode/Pag-decode ng STUN

Ang `mpath-nat` ay isang I/O-free na library para sa pagtukoy ng NAT: inaayos nito ang mga mapped address na nakuha sa STUN probing sa 9 na uri ng gawi ng NAT, at batay sa port offset, tinutukoy nito kung predictable ang symmetric NAT at kung maaari itong direktang i-hole-punch.

Ang parehong crate ay nagbibigay din ng pag-encode at pag-decode ng RFC 5389 STUN binding message, pag-parse ng mga NAT-PMP at PCP port-mapping message, at mga kalkulasyon ng EWMA at hedge delay na maaaring gamitin sa concurrent probing.

## Paggamit at Interface

```rust
//! Ipinapakita ang pag-encode at pag-decode ng STUN binding message, pati ang klasipikasyon ng gawi ng NAT.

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

  // I-encode ang request at basahin ang sagot, i-verify na magkatugma ang FINGERPRINT at mga field
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // Bumuo ng response na may mapped address at i-decode ito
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

  // Gamitin ang mga naobserbahang resulta para matukoy ang gawi ng NAT: hindi nagbago ang mapping at walang natanggap na response para sa pagpapalit ng IP/port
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

Ang kumpletong code ay makikita sa [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs).

### `NatType`

Isang enum na may 9 na value, na umaayon sa RFC 5780 at sa symmetric NAT na may predictable na stride:

- `OpenInternet`: magkatugma ang local public address at ang mapped address.
- `NoPat`: public IP, ngunit 1:1 na binago ang port.
- `FullCone`, `Restricted`, `PortRestricted`: mga cone NAT na may endpoint-independent mapping; ang pagkakaiba ay nasa inbound filtering conditions.
- `Symmetric`: nagbabago ang mapped port ayon sa destination address, at hindi predictable ang offset.
- `SymUdpFirewall`: pinapayagan lamang ang mga destination na may existing outbound record; hindi nagbabago ang mismong mapping ayon sa destination.
- `SymmetricEasyInc`, `SymmetricEasyDec`: tumataas ang port ayon sa fixed na positive o negative stride, kaya predictable at magagamit para sa port spraying.

Mga pantulong sa pagtukoy: `is_open`, `is_cone`, `is_easy_sym`, `is_symmetric`. Para sa serialization, gamitin ang `as_u8` / `from_u8`, at ipatupad ang `Encode` / `Decode`.

### `NatClassifier`

Tinatanggap ng `NatProbeInput` ang lahat ng raw observation mula sa isang probe:

- `local_addr`: lokal na bound address.
- `mapped_primary`: external address na iniulat ng primary STUN endpoint.
- `mapped_other`: mapping na nakuha mula sa pangalawang STUN endpoint gamit ang parehong lokal na socket.
- `mapped_stun_li`: maraming independiyenteng STUN mapping na naitala ayon sa order ng query.
- `recv_change_ip_port`, `recv_change_port`: kung nakarating ang RFC 5780 na change-IP/change-port response.
- `port_sample_li`: mga mapped port na nakuha mula sa sunud-sunod na binding, na ginagamit para mahinuha ang stride.

Ang `NatClassifier::classify(&input)` ay nagbabalik ng `NatReport { nat, mapped, stride }`. Ang `stride` ay ang inferred port stride; kung hindi ito maiiinfer, 0 ito.

### Mga STUN Message

Ang `StunReq` ay kumakatawan sa Binding Request, at ang mga field nito ay 12-byte na `tx_id`, `change_ip`, `change_port`, at `add_fingerprint`. Isinusulat ng `encode_to(&mut buf)` ang message at ibinabalik ang haba nito; sinusuri naman ng `decode_from(pkt)` ang magic cookie at FINGERPRINT. Ang `StunResp` ay naglalaman ng dalawang optional na endpoint, `mapped` at `other`, at pareho ang encode/decode interface.

### Port Mapping

- `MapRequest` + `MapProtocol`: binubuo ng `encode_natpmp` ang NAT-PMP request, habang binubuo naman ng `encode_pcp` ang PCP request.
- `decode_natpmp_map` / `decode_pcp_map`: nagpa-parse ng response para makuha ang `MapLease` o `PcpMapResponse`.
- `renew_after_sec`: nagbibigay ng renewal time batay sa lease duration.

### Pagtatantya ng Delay

Pinagsasama-sama ng `EwmaRtt` ang mga successful sample gamit ang `record_ok(rtt_us)` (alpha ay 1/4); kapag may failure, naglalakad ito ng exponential backoff sa pamamagitan ng `record_fail(now_ns)` pabalik sa cooldown, at sinusuri ng `in_cooldown` kung nasa cooldown pa rin ito.

Kinukuha ng `adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` ang p75 ng RTT na pinagsama sa 1.5, pagkatapos ikinukulong sa loob ng ibinigay na range para gamitin bilang hedge delay sa concurrent requests; kung walang sample, ibinabalik nito ang `fallback`.

### Mga Kaugnay na Crate

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec): binary read/write at `Encode` / `Decode`.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): gumagamit ng resulta ng klasipikasyon para pumili ng hole-punching strategy.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): nag-simulate ng 9-state NAT gateway.
