# Dosbarthu ymddygiad NAT a chodio/dadgodio STUN

Mae `mpath-nat` yn llyfrgell benderfynu NAT heb I/O: mae'n trefnu cyfeiriadau mapio a gannir drwy ganfod STUN yn 9 math o ymddygiad NAT, ac yn penderfynu a yw NAT symmetric yn ragweladwy yn ôl gwahaniaeth y port ac a ellir agor twll yn uniongyrchol.

Mae'r un crate hefyd yn darparu codio/dadgodio pecynnau mewnoliad STUN RFC 5389, dadansoddi pecynnau mapio port NAT-PMP a PCP, yn ogystal â chyfrifiadau EWMA a oedi gwrthbwyso a ailddefnyddir ar gyfer canfod cyfochrog.

## Defnydd a rhyngwyneb

```rust
//! Dangos codio/dadgodio pecynnau mewnoliad STUN a dosbarthu ymddygiad NAT.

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

  // Codwch y cais a'i darllen yn ôl i wirio bod yr FINGERPRINT a'r meysydd yn cyd-fynd
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // Creu ymateb sy'n cario cyfeiriad mapio a'i dadgodio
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

  // Penderfynwch ymddygiad NAT yn ôl yr arsylwadau: nid yw'r mapio wedi newid ac ni dderbyniwyd ymateb newid IP/port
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

Gweler [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs) am y cod cyflawn.

### `NatType`

Enumeraciad â 9 gwerth, yn cyd-fynd â RFC 5780 a NAT symmetric â cham ragweladwy:

- `OpenInternet`: mae cyfeiriad cyhoeddus y peiriant leol yn cyfateb i'r cyfeiriad mapio.
- `NoPat`: IP cyhoeddus, ond mae'r port wedi'i ailysgrifennu'n 1:1.
- `FullCone`, `Restricted`, `PortRestricted`: NAT conig â mapio annibynnol ar bwynt terfynol; y gwahaniaeth yw telerau hidlo derbyniol.
- `Symmetric`: mae'r port mapio yn newid yn ôl cyfeiriad y targed, ac nid yw'r gwahaniaeth yn ragweladwy.
- `SymUdpFirewall`: dim ond targedau sydd â gofnod allforio presennol a ganiateir; nid yw'r mapio ei hun yn newid yn ôl y targed.
- `SymmetricEasyInc`, `SymmetricEasyDec`: mae'r port yn cynyddu neu'n gostwng yn ôl cam positif/negatif sefydlog, felly mae'n ragweladwy ac yn addas ar gyfer sbrwylio port.

Cynorthwyaethau penderfynu: `is_open`, `is_cone`, `is_easy_sym`, `is_symmetric`. Defnyddiwch `as_u8` / `from_u8` ar gyfer cyfresioli, a gwireddir `Encode` / `Decode`.

### `NatClassifier`

Mae `NatProbeInput` yn derbyn yr holl arsylwadau craidd o un canfod:

- `local_addr`: cyfeiriad mewnoliad lleol.
- `mapped_primary`: y cyfeiriad allanol a adroddir gan bwynt terfynol STUN prifol.
- `mapped_other`: y mapio a geir pan ofynnir i ail bwynt terfynol STUN o'r un soced leol.
- `mapped_stun_li`: sawl mapio STUN annibynnol a gofnodir yn ôl trefn yr ymholiadau.
- `recv_change_ip_port`, `recv_change_port`: a yw pecynnau ymateb newid IP/newid port RFC 5780 wedi cyrraedd.
- `port_sample_li`: portiau mapio a gannir drwy sawl mewnoliad trefnus, ar gyfer tywys y cam.

Mae `NatClassifier::classify(&input)` yn dychwelyd `NatReport { nat, mapped, stride }`. Mae `stride` yn gam port a ddyfarnwyd; os na ellir ei ddyfarnu, mae'n 0.

### Pecynnau STUN

Mae `StunReq` yn cynrychioli Binding Request, gyda meysydd 12 beit `tx_id`, `change_ip`, `change_port` ac `add_fingerprint`. Mae `encode_to(&mut buf)` yn ysgrifennu'r pecyn ac yn dychwelyd ei hyd, tra bod `decode_from(pkt)` yn gwirio'r magic cookie a'r FINGERPRINT. Mae `StunResp` yn cario dau bwynt terfynol ddewisol, `mapped` ac `other`, ac mae'r rhyngwynebau codio/dadgodio yr un fath.

### Mapio port

- `MapRequest` + `MapProtocol`: mae `encode_natpmp` yn cynhyrchu cais NAT-PMP, tra bod `encode_pcp` yn cynhyrchu cais PCP.
- `decode_natpmp_map` / `decode_pcp_map`: dadansoddi'r ymateb i gael `MapLease` neu `PcpMapResponse`.
- `renew_after_sec`: cyfrifo amser adnewyddu yn ôl y cyfnod rhent.

### Amcangyfrif oedi

Mae `EwmaRtt` yn defnyddio `record_ok(rtt_us)` i gyfuno samplau llwyddiannus (alpha = 1/4), mae `record_fail(now_ns)` yn achosi ymddeolad esbonyddol i gyfnod oeri, a gall `in_cooldown` wirio a yw'r oeri yn parhau.

Mae `adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` yn cymryd p75 o'r RTT, ei luosi â 1.5, a'i gyfyngu o fewn yr ystod a roddir fel oedi gwrthbwyso ar gyfer ceisiadau cyfochrog; os nad oes samplau, mae'n dychwelyd `fallback`.

### Crateiau cysylltiedig

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec): darllen/ysgrifennu binaraidd a `Encode` / `Decode`.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): defnyddio canlyniadau dosbarthu i ddewis strategaeth agor twll.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): efelychu porthllan NAT â 9 cyflwr.
