# NAT ਵਿਹਾਰ ਵਰਗੀਕਰਨ ਅਤੇ STUN ਐਨਕੋਡਿੰਗ/ਡੀਕੋਡਿੰਗ

`mpath-nat` ਇੱਕ ਬਿਨਾਂ I/O ਵਾਲੀ NAT ਨਿਰਧਾਰਣ ਲਾਇਬ੍ਰੇਰੀ ਹੈ: ਇਹ STUN ਜਾਂਚ ਰਾਹੀਂ ਪ੍ਰਾਪਤ ਮੈਪ ਕੀਤੇ ਪਤਿਆਂ ਨੂੰ 9 ਕਿਸਮਾਂ ਦੇ NAT ਵਿਹਾਰਾਂ ਵਿੱਚ ਸੰਗਠਿਤ ਕਰਦੀ ਹੈ, ਅਤੇ ਪੋਰਟ ਆਫ਼ਸੈੱਟ ਦੇ ਆਧਾਰ 'ਤੇ ਨਿਰਧਾਰਤ ਕਰਦੀ ਹੈ ਕਿ ਸਮਮਿਤ NAT ਦਾ ਅਨੁਮਾਨ ਲਗਾਇਆ ਜਾ ਸਕਦਾ ਹੈ ਜਾਂ ਨਹੀਂ, ਅਤੇ ਕੀ ਸਿੱਧਾ ਹੋਲ ਪੈਦਾ ਕੀਤਾ ਜਾ ਸਕਦਾ ਹੈ।

ਇਹੀ crate RFC 5389 STUN ਬਾਈਂਡਿੰਗ ਸੰਦੇਸ਼ਾਂ ਦੀ ਐਨਕੋਡਿੰਗ/ਡੀਕੋਡਿੰਗ, NAT-PMP ਅਤੇ PCP ਪੋਰਟ-ਮੈਪਿੰਗ ਸੰਦੇਸ਼ਾਂ ਦਾ ਵਿਸ਼ਲੇਸ਼ਣ, ਅਤੇ ਸਮਕਾਲੀ ਜਾਂਚਾਂ ਵਿੱਚ ਮੁੜ ਵਰਤੇ ਜਾਣ ਵਾਲੇ EWMA ਅਤੇ ਹੈਜ਼ ਡਿਲੇ ਦੀ ਗਣਨਾ ਵੀ ਪ੍ਰਦਾਨ ਕਰਦਾ ਹੈ।

## ਵਰਤੋਂ ਅਤੇ ਇੰਟਰਫੇਸ

```rust
//! STUN ਬਾਈਂਡਿੰਗ ਸੰਦੇਸ਼ਾਂ ਦੀ ਐਨਕੋਡਿੰਗ/ਡੀਕੋਡਿੰਗ ਅਤੇ NAT ਵਿਹਾਰ ਵਰਗੀਕਰਨ ਦਾ ਪ੍ਰਦਰਸ਼ਨ।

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

  // ਅਨੁਰੋਧ ਐਨਕੋਡ ਕਰੋ ਅਤੇ ਵਾਪਸ ਪੜ੍ਹੋ; FINGERPRINT ਅਤੇ ਫੀਲਡਾਂ ਦੀ ਮੇਲ ਜਾਂਚੋ
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // ਮੈਪ ਕੀਤੇ ਪਤੇ ਨਾਲ ਜਵਾਬ ਬਣਾਓ ਅਤੇ ਡੀਕੋਡ ਕਰੋ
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

  // ਨਿਰੀਖਣ ਨਤੀਜਿਆਂ ਦੇ ਆਧਾਰ 'ਤੇ NAT ਵਿਹਾਰ ਨਿਰਧਾਰਤ ਕਰੋ: ਮੈਪਿੰਗ ਨਹੀਂ ਬਦਲੀ ਅਤੇ IP/ਪੋਰਟ ਬਦਲਣ ਵਾਲਾ ਕੋਈ ਜਵਾਬ ਨਹੀਂ ਮਿਲਿਆ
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

ਪੂਰਾ ਕੋਡ [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs) ਵਿੱਚ ਹੈ।

### `NatType`

9 ਮੁੱਲਾਂ ਵਾਲਾ ਇਨਮ, RFC 5780 ਅਤੇ ਅਨੁਮਾਨਯੋਗ ਕਦਮ-ਲੰਬਾਈ ਵਾਲੇ ਸਮਮਿਤ NAT ਨਾਲ ਸੰਰੇਖਿਤ:

- `OpenInternet`: ਸਥਾਨਕ ਸਾਰਵਜਨਿਕ ਪਤਾ ਅਤੇ ਮੈਪ ਕੀਤਾ ਪਤਾ ਇੱਕੋ ਜਿਹੇ ਹਨ।
- `NoPat`: ਸਾਰਵਜਨਿਕ IP, ਪਰ ਪੋਰਟ ਨੂੰ 1:1 ਢੰਗ ਨਾਲ ਬਦਲਿਆ ਗਿਆ ਹੈ।
- `FullCone`, `Restricted`, `PortRestricted`: ਐਂਡਪੁਆਇੰਟ-ਸੁਤੰਤਰ ਮੈਪਿੰਗ ਵਾਲੇ ਕੋਨ NAT; ਫ਼ਰਕ ਇਨਬਾਊਂਡ ਫਿਲਟਰਿੰਗ ਸ਼ਰਤਾਂ ਵਿੱਚ ਹੈ।
- `Symmetric`: ਮੈਪ ਕੀਤਾ ਪੋਰਟ ਗੰਤਵਿ ਪਤੇ ਦੇ ਨਾਲ ਬਦਲਦਾ ਹੈ, ਆਫ਼ਸੈੱਟ ਦਾ ਅਨੁਮਾਨ ਨਹੀਂ ਲਗਾਇਆ ਜਾ ਸਕਦਾ।
- `SymUdpFirewall`: ਕੇਵਲ ਪਹਿਲਾਂ ਤੋਂ ਮੌਜੂਦ ਆਉਟਬਾਊਂਡ ਰਿਕਾਰਡ ਵਾਲੇ ਗੰਤਵਿਆਂ ਨੂੰ ਪਾਰ ਕਰਨ ਦੀ ਆਗਿਆ ਦਿੰਦਾ ਹੈ; ਮੈਪਿੰਗ ਆਪਣੇ ਆਪ ਗੰਤਵਿ ਦੇ ਨਾਲ ਨਹੀਂ ਬਦਲਦੀ।
- `SymmetricEasyInc`, `SymmetricEasyDec`: ਪੋਰਟ ਇੱਕ ਨਿਸ਼ਚਿਤ ਧਨਾਤਮਕ/ਰਿਣਾਤਮਕ ਕਦਮ ਨਾਲ ਵਧਦਾ ਹੈ; ਇਸ ਦਾ ਅਨੁਮਾਨ ਲਗਾਇਆ ਜਾ ਸਕਦਾ ਹੈ ਅਤੇ ਇਸ ਨੂੰ ਪੋਰਟ-ਸਪਰੇਅ ਲਈ ਵਰਤਿਆ ਜਾ ਸਕਦਾ ਹੈ।

ਨਿਰਧਾਰਣ ਸਹਾਇਕ ਫੰਕਸ਼ਨ: `is_open`, `is_cone`, `is_easy_sym`, `is_symmetric`। ਸੀਰੀਅਲਾਈਜ਼ੇਸ਼ਨ ਲਈ `as_u8` / `from_u8`, ਅਤੇ `Encode` / `Decode` ਲਾਗੂ ਕੀਤੇ ਗਏ ਹਨ।

### `NatClassifier`

`NatProbeInput` ਇੱਕ ਜਾਂਚ ਦੇ ਸਾਰੇ ਕੱਚੇ ਨਿਰੀਖਣ ਪ੍ਰਾਪਤ ਕਰਦਾ ਹੈ:

- `local_addr`: ਸਥਾਨਕ ਬਾਈਂਡ ਕੀਤਾ ਪਤਾ।
- `mapped_primary`: ਮੁੱਖ STUN ਐਂਡਪੁਆਇੰਟ ਦੁਆਰਾ ਰਿਪੋਰਟ ਕੀਤਾ ਬਾਹਰੀ ਪਤਾ।
- `mapped_other`: ਇੱਕੋ ਸਥਾਨਕ socket ਵੱਲੋਂ ਦੂਜੇ STUN ਐਂਡਪੁਆਇੰਟ ਲਈ ਕੀਤੇ ਅਨੁਰੋਧ ਤੋਂ ਪ੍ਰਾਪਤ ਮੈਪਿੰਗ।
- `mapped_stun_li`: ਪੁੱਛਗਿੱਛ ਦੇ ਕ੍ਰਮ ਅਨੁਸਾਰ ਰਿਕਾਰਡ ਕੀਤੇ ਕਈ ਸੁਤੰਤਰ STUN ਮੈਪਿੰਗ।
- `recv_change_ip_port`, `recv_change_port`: RFC 5780 ਦੇ IP/ਪੋਰਟ ਬਦਲਣ ਵਾਲੇ ਜਵਾਬ ਪੈਕੇਟ ਪਹੁੰਚੇ ਜਾਂ ਨਹੀਂ।
- `port_sample_li`: ਕ੍ਰਮਵਾਰ ਕਈ ਬਾਈਂਡਿੰਗਾਂ ਤੋਂ ਪ੍ਰਾਪਤ ਮੈਪ ਕੀਤੇ ਪੋਰਟ; ਕਦਮ-ਲੰਬਾਈ ਦਾ ਅਨੁਮਾਨ ਲਗਾਉਣ ਲਈ ਵਰਤੇ ਜਾਂਦੇ ਹਨ।

`NatClassifier::classify(&input)` ਇੱਕ `NatReport { nat, mapped, stride }` ਵਾਪਸ ਕਰਦਾ ਹੈ। `stride` ਪੋਰਟ ਦਾ ਅਨੁਮਾਨਿਤ ਕਦਮ-ਲੰਬਾਈ ਹੈ; ਜੇ ਅਨੁਮਾਨ ਨਾ ਲਗਾਇਆ ਜਾ ਸਕੇ ਤਾਂ ਇਹ 0 ਹੁੰਦਾ ਹੈ।

### STUN ਸੰਦੇਸ਼

`StunReq` Binding Request ਨੂੰ ਦਰਸਾਉਂਦਾ ਹੈ; ਇਸ ਦੇ ਫੀਲਡ 12-ਬਾਈਟ `tx_id`, `change_ip`, `change_port` ਅਤੇ `add_fingerprint` ਹਨ। `encode_to(&mut buf)` ਸੰਦੇਸ਼ ਵਿੱਚ ਲਿਖਦਾ ਹੈ ਅਤੇ ਲੰਬਾਈ ਵਾਪਸ ਕਰਦਾ ਹੈ; `decode_from(pkt)` magic cookie ਅਤੇ FINGERPRINT ਦੀ ਜਾਂਚ ਕਰਦਾ ਹੈ। `StunResp` ਦੋ ਵਿਕਲਪਿਕ ਐਂਡਪੁਆਇੰਟ `mapped` ਅਤੇ `other` ਲੈ ਜਾਂਦਾ ਹੈ; ਇਸ ਦੇ ਐਨਕੋਡਿੰਗ/ਡੀਕੋਡਿੰਗ ਇੰਟਰਫੇਸ ਵੀ ਇੱਕੋ ਜਿਹੇ ਹਨ।

### ਪੋਰਟ ਮੈਪਿੰਗ

- `MapRequest` + `MapProtocol`: `encode_natpmp` NAT-PMP ਅਨੁਰੋਧ ਬਣਾਉਂਦਾ ਹੈ, `encode_pcp` PCP ਅਨੁਰੋਧ ਬਣਾਉਂਦਾ ਹੈ।
- `decode_natpmp_map` / `decode_pcp_map`: ਜਵਾਬਾਂ ਦਾ ਵਿਸ਼ਲੇਸ਼ਣ ਕਰਕੇ `MapLease` ਜਾਂ `PcpMapResponse` ਪ੍ਰਾਪਤ ਕਰਦੇ ਹਨ।
- `renew_after_sec`: ਕਿਰਾਇਆ-ਅਵਧੀ ਦੇ ਆਧਾਰ 'ਤੇ ਨਵੀਨੀਕਰਨ ਦਾ ਸਮਾਂ ਦਿੰਦਾ ਹੈ।

### ਡਿਲੇ ਅਨੁਮਾਨ

`EwmaRtt` `record_ok(rtt_us)` ਰਾਹੀਂ ਸਫਲ ਨਮੂਨਿਆਂ ਨੂੰ ਸੰਯੋਜਿਤ ਕਰਦਾ ਹੈ (alpha 1/4 ਹੈ), `record_fail(now_ns)` ਘਾਤੀ ਰੂਪ ਵਿੱਚ ਵਿਰੋਧ ਵਧਾ ਕੇ ਕੂਲਡਾਊਨ ਵਿੱਚ ਪ੍ਰਵੇਸ਼ ਕਰਦਾ ਹੈ, `in_cooldown` ਜਾਂਚਦਾ ਹੈ ਕਿ ਕੀ ਅਜੇ ਵੀ ਕੂਲਡਾਊਨ ਚੱਲ ਰਿਹਾ ਹੈ।

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` RTT ਦਾ p75 ਮੁੱਲ ਲੈ ਕੇ 1.5 ਨਾਲ ਗੁਣਾ ਕਰਦਾ ਹੈ ਅਤੇ ਨਤੀਜੇ ਨੂੰ ਦਿੱਤੇ ਗਏ ਅੰਤਰਾਲ ਵਿੱਚ ਸੀਮਿਤ ਕਰਦਾ ਹੈ; ਇਸ ਨੂੰ ਸਮਕਾਲੀ ਅਨੁਰੋਧਾਂ ਲਈ ਹੈਜ਼ ਡਿਲੇ ਵਜੋਂ ਵਰਤਿਆ ਜਾਂਦਾ ਹੈ। ਨਮੂਨਾ ਨਾ ਹੋਣ 'ਤੇ `fallback` ਵਾਪਸ ਕਰਦਾ ਹੈ।

### ਸੰਬੰਧਿਤ crate

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec): ਬਾਈਨਰੀ ਪੜ੍ਹਾਈ-ਲਿਖਾਈ ਅਤੇ `Encode` / `Decode`।
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): ਵਰਗੀਕਰਨ ਨਤੀਜਿਆਂ ਦੀ ਵਰਤੋਂ ਕਰਕੇ ਹੋਲ-ਪੈਦਾ ਕਰਨ ਦੀ ਰਣਨੀਤੀ ਚੁਣਦਾ ਹੈ।
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): 9-ਸਥਿਤੀ ਵਾਲੇ NAT ਗੇਟਵੇ ਦਾ ਅਨੁਕਰਣ ਕਰਦਾ ਹੈ।
