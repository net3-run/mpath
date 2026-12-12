# Clasachadh giùlan NAT agus còdachadh/de-chòdachadh STUN

Tha `mpath-nat` na leabharlann gun I/O airson NAT a dhearbhadh: tidsealaichidh e seòlaidhean mapaidh a chaidh a lorg tro rannsachadh STUN gu 9 sheòrsa de ghiùlan NAT, agus co-dhùnaidh e, stèidhichte air gluasad a' phòirt, a bheil NAT shìmeatrach ro-innseach agus an gabh toll a bhriseadh gu dìreach.

Tha an crate seo cuideachd a' toirt seachad còdachadh/de-chòdachadh pacaidean ceangail STUN a rèir RFC 5389, mìneachadh pacaidean mapadh pòirt NAT-PMP agus PCP, agus EWMA agus àireamhachadh dàil-chunnt airson rannsachaidhean co-shìnte.

## Cleachdadh agus eadar-aghaidh

```rust
//! Demo de chòdachadh/de-chòdachadh pacaidean ceangail STUN agus clasachadh giùlan NAT.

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

  // Còdaich iarrtas agus leugh e air ais, gus dearbhadh gu bheil FINGERPRINT agus na fiachdan co-ionann
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // Cruthaich freagairt a tha a' giùlan seòladh mapaidh agus de-chòdaich i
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

  // Cleachd na toraidhean airson giùlan NAT a dhearbhadh: chan eil am mapadh ag atharrachadh agus cha deach freagairt mu atharrachadh IP/pòirt a ghleidheadh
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

Faic [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs) airson a' chòd iomlan.

### `NatType`

Enum le 9 luach, co-sheirmichte ri RFC 5780 agus ri NAT shìmeatrach le ceumannan ro-innseach:

- `OpenInternet`: tha an seòladh poblach ionadail co-ionann ris an seòladh mapaidh.
- `NoPat`: IP poblach, ach chaidh am port ath-sgrìobhadh aig 1:1.
- `FullCone`, `Restricted`, `PortRestricted`: NAT coneach le mapadh neo-eisimeileach bho chrioch; tha e ag eadar-dhealachadh a rèir cumhachan sgaoilidh a-steach.
- `Symmetric`: atharraichidh am port mapaidh a rèir seòladh an amais, agus chan urrainnear an gluasad ro-innse.
- `SymUdpFirewall`: Chan leig e troimh ach ceann-amas aig a bheil clàr a-mach ann mar-thà; chan atharraich am mapadh fhèin a-rèir cheann-amas.
- `SymmetricEasyInc`、`SymmetricEasyDec`: Bidh portan ag àrdachadh a-rèir cheumann seasmhaich deimhinneach/dhìth, ro-innseach agus faodar an cleachdadh airson sgaoileadh portan.

Cuideachadh airson dearbhadh: `is_open`、`is_cone`、`is_easy_sym`、`is_symmetric`. Airson sreathachadh, cleachd `as_u8` / `from_u8`, cuir `Encode` / `Decode` an gnìomh.

### `NatClassifier`

Gabhaidh `NatProbeInput` uile shuidheachadh tùsail aon sgrùdaidh:

- `local_addr`: Seòladh ceangail ionadail.
- `mapped_primary`: An seòladh taobh a-muigh a dh'ainmicheas prìomh cheann-uidhe STUN.
- `mapped_other`: An mapadh a fhuair an aon socket ionadail nuair a dh'iarr e dàrna ceann-uidhe STUN.
- `mapped_stun_li`: Iomadh mapadh STUN neo-eisimeileach air a chlàradh ann an òrdugh nan ceistean.
- `recv_change_ip_port`、`recv_change_port`: An do ràinig pacaidean-atharrachaidh IP/porta mar a tha sònraichte ann an RFC 5780.
- `port_sample_li`: Portan mapaidh bho iomadh ceangal ann an òrdugh, air an cleachdadh gus an ceum a thomhas.

Tilleas `NatClassifier::classify(&input)` `NatReport { nat, mapped, stride }`. 'S e an ceum port a chaidh a thomhas a th' ann an `stride`; 0 nuair nach gabh a thomhas.

### Pacaidean STUN

'S e Iarrtas Binding a chomharraich `StunReq`, le raointean 12 bhait de `tx_id`、`change_ip`、`change_port` agus `add_fingerprint`. Sgrìobhaidh `encode_to(&mut buf)` am pacaid agus tilleas e an fhad; dearbhaich `decode_from(pkt)` an magic cookie agus FINGERPRINT. Thàthaich `StunResp` dà cheann-uidhe roghnach, `mapped` agus `other`, le eadar-aghaidh còdachaidh/de-chòdachaidh co-ionann.

### Mapadh portan

- `MapRequest` + `MapProtocol`: Cruthaichidh `encode_natpmp` iarrtas NAT-PMP, agus cruthaichidh `encode_pcp` iarrtas PCP.
- `decode_natpmp_map` / `decode_pcp_map`: De-chòdaich am freagairt gus `MapLease` no `PcpMapResponse` fhaighinn.
- `renew_after_sec`: Thoir seachad an t-àm ùrachaidh a rèir ùine-beatha a' mhapaidh.

### Measadh dàil

Cleachdaidh `EwmaRtt` `record_ok(rtt_us)` gus sampallan soirbheachail a chruinneachadh (alpha = 1/4), `record_fail(now_ns)` gus cùl-tarraing easbonantach a dhèanamh agus a dhol a-steach do ùine fuarachaidh; ceannaich `in_cooldown` a bheil e fhathast san ùine fuarachaidh.

Gabhaidh `adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` p75 den RTT agus iomadaicheas le 1.5, ga chuingealachadh taobh a-staigh an raoin a chaidh a thoirt seachad, mar dhàil còmhdhail airson iarrtasan co-shìnte; tilleas `fallback` nuair nach eil sampall ann.

### Cratean co-cheangailte

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec): Leughadh is sgrìobhadh dàta-bhinn agus `Encode` / `Decode`.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): Cleachd toraidhean an clasaidh gus ro-innleachd bualadh-toll a thaghadh.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): Simulaidh geata NAT le 9 staid.
