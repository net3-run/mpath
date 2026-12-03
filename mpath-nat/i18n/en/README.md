# NAT Behavior Classification and STUN Codec

`mpath-nat` is an I/O-free NAT classification library: it organizes mapped addresses discovered via STUN probes into 9 NAT behavior types and determines, based on port offset, whether a symmetric NAT is predictable and whether direct hole-punching is possible.

The same crate also provides RFC 5389 STUN binding message codec, NAT-PMP and PCP port mapping message parsing, and EWMA and hedged latency calculations for reuse in concurrent probing.

## Usage and API

```rust
//! Demonstrates STUN binding message codec and NAT behavior classification.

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

  // Encode a request, read it back, and verify FINGERPRINT and field consistency
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // Construct a response carrying mapped addresses and decode it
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

  // Determine NAT behavior from observations: mapping unchanged and no change-IP/change-port responses received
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

Full code: [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs).

### `NatType`

A 9-value enum aligned with RFC 5780 and symmetric NATs with predictable stride:

- `OpenInternet`: the local public address matches the mapped address.
- `NoPat`: public IP, but the port is rewritten 1:1.
- `FullCone`, `Restricted`, `PortRestricted`: endpoint-independent mapped cone NATs, differing only in inbound filtering rules.
- `Symmetric`: the mapped port changes with the destination address; the offset is unpredictable.
- `SymUdpFirewall`: only allows destinations with existing outbound records; the mapping itself does not change with the destination.
- `SymmetricEasyInc`, `SymmetricEasyDec`: the port increments by a fixed positive/negative stride; predictable and usable for port spraying.

Helper predicates: `is_open`, `is_cone`, `is_easy_sym`, `is_symmetric`. Serialization via `as_u8` / `from_u8`; implements `Encode` / `Decode`.

### `NatClassifier`

`NatProbeInput` accepts all raw observations from a single probe:

- `local_addr`: the local binding address.
- `mapped_primary`: the external address reported by the primary STUN endpoint.
- `mapped_other`: the mapping obtained from a second STUN endpoint using the same local socket.
- `mapped_stun_li`: multiple independent STUN mappings recorded in query order.
- `recv_change_ip_port`, `recv_change_port`: whether RFC 5780 change-IP / change-port replies arrived.
- `port_sample_li`: mapped ports from multiple sequential bindings, used to infer the stride.

`NatClassifier::classify(&input)` returns `NatReport { nat, mapped, stride }`. `stride` is the inferred port stride; 0 when it cannot be inferred.

### STUN Messages

`StunReq` represents a Binding Request with fields: a 12-byte `tx_id`, `change_ip`, `change_port`, and `add_fingerprint`. `encode_to(&mut buf)` writes the message and returns its length; `decode_from(pkt)` validates the magic cookie and FINGERPRINT. `StunResp` carries two optional endpoints, `mapped` and `other`, with the same codec interface.

### Port Mapping

- `MapRequest` + `MapProtocol`: `encode_natpmp` produces a NAT-PMP request; `encode_pcp` produces a PCP request.
- `decode_natpmp_map` / `decode_pcp_map`: parse responses into `MapLease` or `PcpMapResponse`.
- `renew_after_sec`: computes the renewal time based on the lease period.

### Latency Estimation

`EwmaRtt` folds successful samples via `record_ok(rtt_us)` (alpha = 1/4), enters an exponential-backoff cooldown on `record_fail(now_ns)`, and `in_cooldown` checks whether the cooldown is still active.

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` takes the p75 of the RTTs multiplied by 1.5, clamped to the given range, as the hedged delay for concurrent requests; returns `fallback` when no samples are available.

### Related Crates

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec): binary I/O and `Encode` / `Decode`.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): selects hole-punching strategies based on classification results.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): simulates a 9-state NAT gateway.
