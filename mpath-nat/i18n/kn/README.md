# NAT ವರ್ತನೆ ವರ್ಗೀಕರಣ ಮತ್ತು STUN ಎನ್‌ಕೋಡಿಂಗ್/ಡಿಕೋಡಿಂಗ್

`mpath-nat` ಎಂಬುದು ಯಾವುದೇ I/O ಅಗತ್ಯವಿಲ್ಲದ NAT ನಿರ್ಣಯ ಲೈಬ್ರರಿಯಾಗಿದೆ: STUN ಪತ್ತೆಯಿಂದ ಸಿಕ್ಕ ಮ್ಯಾಪ್ ಮಾಡಿದ ವಿಳಾಸಗಳನ್ನು 9 ಬಗೆಯ NAT ವರ್ತನೆಗಳಾಗಿ ವ್ಯವಸ್ಥಿತಗೊಳಿಸಿ, ಪೋರ್ಟ್ ಆಫ್‌ಸೆಟ್ ಆಧರಿಸಿ ಸಮ್ಮಿತೀಯ NAT ಪೂರ್ವನಿರ್ಣಯಿಸಬಹುದೇ ಮತ್ತು ನೇರವಾಗಿ ಹೋಲ್-ಪಂಚಿಂಗ್ ಮಾಡಬಹುದೇ ಎಂಬುದನ್ನು ನಿರ್ಧರಿಸುತ್ತದೆ.

ಇದೇ crate RFC 5389 STUN ಬೈಂಡಿಂಗ್ ಪ್ಯಾಕೆಟ್‌ಗಳ ಎನ್‌ಕೋಡಿಂಗ್/ಡಿಕೋಡಿಂಗ್, NAT-PMP ಮತ್ತು PCP ಪೋರ್ಟ್ ಮ್ಯಾಪಿಂಗ್ ಪ್ಯಾಕೆಟ್‌ಗಳ ವಿಶ್ಲೇಷಣೆ, ಜೊತೆಗೆ ಸಮಕಾಲಿಕ ಪತ್ತೆಗಳಿಗೆ ಮರುಬಳಕೆಯಾಗುವ EWMA ಮತ್ತು ಹೆಡ್ಜಿಂಗ್ ವಿಳಂಬದ ಲೆಕ್ಕಾಚಾರವನ್ನೂ ಒದಗಿಸುತ್ತದೆ.

## ಬಳಕೆ ಮತ್ತು ಇಂಟರ್‌ಫೇಸ್

```rust
//! STUN ಬೈಂಡಿಂಗ್ ಪ್ಯಾಕೆಟ್‌ಗಳ ಎನ್‌ಕೋಡಿಂಗ್/ಡಿಕೋಡಿಂಗ್ ಮತ್ತು NAT ವರ್ತನೆ ವರ್ಗೀಕರಣದ ಪ್ರದರ್ಶನ.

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

  // ಅನುರೋಧವನ್ನು ಎನ್‌ಕೋಡ್ ಮಾಡಿ ಮರುಪಠಿಸಿ, FINGERPRINT ಮತ್ತು ಫೀಲ್ಡ್‌ಗಳು ಹೊಂದಿಕೆಯಾಗುತ್ತವೆಯೇ ಎಂದು ಪರಿಶೀಲಿಸಿ
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // ಮ್ಯಾಪ್ ಮಾಡಿದ ವಿಳಾಸವನ್ನು ಒಳಗೊಂಡ ಪ್ರತಿಕ್ರಿಯೆಯನ್ನು ರಚಿಸಿ ಡಿಕೋಡ್ ಮಾಡಿ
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

  // ವೀಕ್ಷಣಾ ಫಲಿತಾಂಶಗಳ ಆಧಾರದ ಮೇಲೆ NAT ವರ್ತನೆಯನ್ನು ನಿರ್ಧರಿಸಿ: ಮ್ಯಾಪಿಂಗ್ ಬದಲಾಗಿಲ್ಲ ಮತ್ತು IP/ಪೋರ್ಟ್ ಬದಲಾವಣೆಯ ಪ್ರತಿಕ್ರಿಯೆ ಸಿಕ್ಕಿಲ್ಲ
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

ಪೂರ್ಣ ಕೋಡ್‌ಗಾಗಿ [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs) ನೋಡಿ.

### `NatType`

RFC 5780 ಮತ್ತು ಪೂರ್ವನಿರ್ಣಯಿಸಬಹುದಾದ ಹೆಜ್ಜೆ-ದೂರದ ಸಮ್ಮಿತೀಯ NATಗೆ ಹೊಂದುವ 9 ಮೌಲ್ಯಗಳ ಎನ್ಯುಮ್:

- `OpenInternet`: ಸ್ಥಳೀಯ ಸಾರ್ವಜನಿಕ ವಿಳಾಸ ಮತ್ತು ಮ್ಯಾಪ್ ಮಾಡಿದ ವಿಳಾಸ ಒಂದೇ.
- `NoPat`: ಸಾರ್ವಜನಿಕ IP, ಆದರೆ ಪೋರ್ಟ್ ಅನ್ನು 1:1 ರೀತಿಯಲ್ಲಿ ಬದಲಾಯಿಸಲಾಗಿದೆ.
- `FullCone`, `Restricted`, `PortRestricted`: ಎಂಡ್‌ಪಾಯಿಂಟ್‌ನಿಂದ ಸ್ವತಂತ್ರವಾದ ಮ್ಯಾಪಿಂಗ್ ಇರುವ ಕೋನ್ NAT; ವ್ಯತ್ಯಾಸವು ಒಳಬರುವ ಫಿಲ್ಟರಿಂಗ್ ಷರತ್ತುಗಳಲ್ಲಿದೆ.
- `Symmetric`: ಮ್ಯಾಪ್ ಮಾಡಿದ ಪೋರ್ಟ್ ಗಮ್ಯ ವಿಳಾಸದೊಂದಿಗೆ ಬದಲಾಗುತ್ತದೆ; ಆಫ್‌ಸೆಟ್ ಪೂರ್ವನಿರ್ಣಯಿಸಲಾಗದು.
- `SymUdpFirewall`: ಈಗಾಗಲೇ ಹೊರಹೋಗುವ ದಾಖಲೆ ಇರುವ ಗಮ್ಯಗಳಿಗೆ ಮಾತ್ರ ಅನುಮತಿಸುತ್ತದೆ; ಮ್ಯಾಪಿಂಗ್ ಸ್ವತಃ ಗಮ್ಯದೊಂದಿಗೆ ಬದಲಾಗುವುದಿಲ್ಲ.
- `SymmetricEasyInc`, `SymmetricEasyDec`: ಪೋರ್ಟ್ ಸ್ಥಿರ ಧನ/ಋಣ ಹೆಜ್ಜೆ-ದೂರದಿಂದ ಹೆಚ್ಚುತ್ತದೆ; ಪೂರ್ವನಿರ್ಣಯಿಸಬಹುದಾಗಿದ್ದು ಪೋರ್ಟ್ ಸ್ಪ್ರೇಯಿಂಗ್‌ಗೆ ಬಳಸಬಹುದು.

ನಿರ್ಣಯ ಸಹಾಯಕಗಳು: `is_open`, `is_cone`, `is_easy_sym`, `is_symmetric`. ಸೀರಿಯಲೈಸೇಶನ್‌ಗೆ `as_u8` / `from_u8` ಬಳಸಲಾಗುತ್ತದೆ ಮತ್ತು `Encode` / `Decode` ಅನ್ನು ಅನುಷ್ಠಾನಗೊಳಿಸಲಾಗಿದೆ.

### `NatClassifier`

`NatProbeInput` ಒಂದು ಪತ್ತೆಯ ಎಲ್ಲಾ ಮೂಲ ವೀಕ್ಷಣೆಗಳನ್ನು ಸ್ವೀಕರಿಸುತ್ತದೆ:

- `local_addr`: ಸ್ಥಳೀಯ ಬೈಂಡ್ ಮಾಡಿದ ವಿಳಾಸ.
- `mapped_primary`: ಮುಖ್ಯ STUN ಎಂಡ್‌ಪಾಯಿಂಟ್ ವರದಿ ಮಾಡಿದ ಹೊರಗಿನ ವಿಳಾಸ.
- `mapped_other`: ಅದೇ ಸ್ಥಳೀಯ socket ನಿಂದ ಎರಡನೇ STUN ಎಂಡ್‌ಪಾಯಿಂಟ್‌ಗೆ ಮಾಡಿದ ಅನುರೋಧದಿಂದ ಸಿಕ್ಕ ಮ್ಯಾಪಿಂಗ್.
- `mapped_stun_li`: ಪ್ರಶ್ನೆಗಳ ಕ್ರಮದಲ್ಲಿ ದಾಖಲಿಸಲಾದ ಹಲವು ಸ್ವತಂತ್ರ STUN ಮ್ಯಾಪಿಂಗ್‌ಗಳು.
- `recv_change_ip_port`, `recv_change_port`: RFC 5780 ರ IP ಬದಲಾವಣೆ/ಪೋರ್ಟ್ ಬದಲಾವಣೆ ಪ್ರತಿಕ್ರಿಯೆ ಪ್ಯಾಕೆಟ್‌ಗಳು ತಲುಪಿದವೆಯೇ ಎಂಬುದು.
- `port_sample_li`: ಕ್ರಮಬದ್ಧವಾಗಿ ಹಲವು ಬಾರಿ ಬೈಂಡ್ ಮಾಡುವುದರಿಂದ ಸಿಕ್ಕ ಮ್ಯಾಪ್ ಮಾಡಿದ ಪೋರ್ಟ್‌ಗಳು; ಹೆಜ್ಜೆ-ದೂರವನ್ನು ಊಹಿಸಲು ಬಳಸಲಾಗುತ್ತದೆ.

`NatClassifier::classify(&input)` `NatReport { nat, mapped, stride }` ಅನ್ನು ಹಿಂತಿರುಗಿಸುತ್ತದೆ. `stride` ಎಂಬುದು ಊಹಿಸಲಾದ ಪೋರ್ಟ್ ಹೆಜ್ಜೆ-ದೂರ; ಊಹಿಸಲಾಗದಿದ್ದಾಗ ಅದು 0 ಆಗಿರುತ್ತದೆ.

### STUN ಪ್ಯಾಕೆಟ್‌ಗಳು

`StunReq` ಎಂಬುದು Binding Request ಅನ್ನು ಸೂಚಿಸುತ್ತದೆ; ಅದರ ಫೀಲ್ಡ್‌ಗಳು 12 ಬೈಟ್‌ಗಳ `tx_id`, `change_ip`, `change_port` ಮತ್ತು `add_fingerprint`. `encode_to(&mut buf)` ಪ್ಯಾಕೆಟ್‌ಗೆ ಬರೆಯುತ್ತದೆ ಮತ್ತು ಉದ್ದವನ್ನು ಹಿಂತಿರುಗಿಸುತ್ತದೆ; `decode_from(pkt)` magic cookie ಮತ್ತು FINGERPRINT ಅನ್ನು ಪರಿಶೀಲಿಸುತ್ತದೆ. `StunResp` ಎಂಬುದು `mapped` ಮತ್ತು `other` ಎಂಬ ಎರಡು ಆಯ್ಕೆಯ ಎಂಡ್‌ಪಾಯಿಂಟ್‌ಗಳನ್ನು ಒಳಗೊಂಡಿದ್ದು, ಅದರ ಎನ್‌ಕೋಡಿಂಗ್/ಡಿಕೋಡಿಂಗ್ ಇಂಟರ್‌ಫೇಸ್ ಸಹ ಅದೇ ಆಗಿದೆ.

### ಪೋರ್ಟ್ ಮ್ಯಾಪಿಂಗ್

- `MapRequest` + `MapProtocol`: `encode_natpmp` NAT-PMP ಅನುರೋಧವನ್ನು ರಚಿಸುತ್ತದೆ; `encode_pcp` PCP ಅನುರೋಧವನ್ನು ರಚಿಸುತ್ತದೆ.
- `decode_natpmp_map` / `decode_pcp_map`: ಪ್ರತಿಕ್ರಿಯೆಗಳನ್ನು ವಿಶ್ಲೇಷಿಸಿ `MapLease` ಅಥವಾ `PcpMapResponse` ಅನ್ನು ಪಡೆಯುತ್ತದೆ.
- `renew_after_sec`: ಲೀಸ್ ಅವಧಿಯ ಆಧಾರದ ಮೇಲೆ ಮರುನವೀಕರಣ ಸಮಯವನ್ನು ನೀಡುತ್ತದೆ.

### ವಿಳಂಬ ಅಂದಾಜು

`EwmaRtt` ಯಶಸ್ವಿ ಮಾದರಿಗಳನ್ನು `record_ok(rtt_us)` ಮೂಲಕ ಸಂಯೋಜಿಸುತ್ತದೆ (alpha 1/4); `record_fail(now_ns)` ಘಾತೀಯ ವಿಳಂಬದೊಂದಿಗೆ ಕೂಲ್‌ಡೌನ್‌ಗೆ ಪ್ರವೇಶಿಸುತ್ತದೆ; `in_cooldown` ಇನ್ನೂ ಕೂಲ್‌ಡೌನ್‌ನಲ್ಲಿದೆಯೇ ಎಂಬುದನ್ನು ಪರಿಶೀಲಿಸುತ್ತದೆ.

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` RTTನ p75 ಅನ್ನು 1.5ರಿಂದ ಗುಣಿಸಿ, ನೀಡಿದ ವ್ಯಾಪ್ತಿಯೊಳಗೆ ನಿರ್ಬಂಧಿಸಿ, ಸಮಕಾಲಿಕ ಅನುರೋಧಗಳಿಗೆ ಹೆಡ್ಜಿಂಗ್ ವಿಳಂಬವಾಗಿ ಬಳಸುತ್ತದೆ; ಮಾದರಿಗಳಿಲ್ಲದಿದ್ದಾಗ `fallback` ಅನ್ನು ಹಿಂತಿರುಗಿಸುತ್ತದೆ.

### ಸಂಬಂಧಿತ crateಗಳು

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec): ಬೈನರಿ ಓದು-ಬರಹ ಮತ್ತು `Encode` / `Decode`.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): ವರ್ಗೀಕರಣ ಫಲಿತಾಂಶಗಳನ್ನು ಬಳಸಿ ಹೋಲ್-ಪಂಚಿಂಗ್ ತಂತ್ರವನ್ನು ಆಯ್ಕೆಮಾಡುತ್ತದೆ.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): 9-ಸ್ಥಿತಿಗಳ NAT ಗೇಟ್‌ವೇ ಅನ್ನು ಅನುಕರಿಸುತ್ತದೆ.
