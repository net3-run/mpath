# Aicmiú iompraíochta NAT agus códú/díchódú STUN

Is leabharlann chinnteoireachta NAT gan I/O í `mpath-nat`: eagraíonn sí na seoltaí mapála a fhaightear ó fhiosrú STUN ina 9 n-iompar NAT, agus cinneann sí, bunaithe ar fhritháireamh na bport, an bhfuil NAT siméadrach intuartha agus an féidir tolladh díreach a dhéanamh.

Soláthraíonn an crate céanna freisin códú/díchódú pacáistí ceangail STUN de réir RFC 5389, anailís ar phacáistí mapála port NAT-PMP agus PCP, chomh maith le EWMA agus ríomh moille fálaithe le húsáid arís do fhiosruithe comhthreomhara.

## Úsáid agus comhéadan

```rust
//! Léiríonn sé códú/díchódú pacáistí ceangail STUN agus aicmiú iompraíochta NAT.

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

  // Códaigh an t-iarratas agus léigh ar ais é, fíoraigh go bhfuil FINGERPRINT agus na réimsí comhsheasmhach
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // Tóg freagra ina bhfuil seoladh mapála agus díchódaigh é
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

  // Cinneadh iompraíocht NAT ó na breathnuithe: seoladh mapála gan athrú agus níor fhaightear freagra a athraíonn IP/port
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

Tá an cód iomlán le fáil in [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs).

### `NatType`

Enum le 9 luach, ag teacht le RFC 5780 agus le NAT siméadrach a bhfuil céim intuartha aige:

- `OpenInternet`: tá seoladh poiblí an mheaisín áitiúil mar an gcéanna leis an seoladh mapála.
- `NoPat`: IP poiblí, ach athraítear an port ar bhonn 1:1.
- `FullCone`, `Restricted`, `PortRestricted`: NAT cónach le mapáil neamhspleách ar an gcríochphointe; is iad na coinníollacha scagtha isteach an difríocht eatarthu.
- `Symmetric`: athraíonn an port mapála de réir sheoladh an chinn scríbe, agus ní féidir an fritháireamh a thuar.
- `SymUdpFirewall`: ní scaoiltear ach cinn scríbe a bhfuil taifead amach acu cheana; ní athraíonn an mhapáil féin de réir an chinn scríbe.
- `SymmetricEasyInc`, `SymmetricEasyDec`: méadaítear an port de réir céime seasta deimhní nó diúltaí; tá sé intuartha agus úsáidtear é le haghaidh spraeála port.

Cúntóirí cinnteoireachta: `is_open`, `is_cone`, `is_easy_sym`, `is_symmetric`. Úsáidtear `as_u8` / `from_u8` le haghaidh seicheamhaithe, agus cuirtear `Encode` / `Decode` i bhfeidhm.

### `NatClassifier`

Faigheann `NatProbeInput` na breathnuithe bunaidh uile ó fhiosrú amháin:

- `local_addr`: an seoladh áitiúil atá ceangailte.
- `mapped_primary`: an seoladh seachtrach a thuairiscíonn an phríomhchríochphointe STUN.
- `mapped_other`: an mhapáil a fhaightear nuair a iarrtar ar an dara críochphointe STUN ón socóg áitiúil chéanna.
- `mapped_stun_li`: mapálacha STUN neamhspleácha iolracha a thaifeadtar de réir ord na bhfiosruithe.
- `recv_change_ip_port`, `recv_change_port`: ar tháinig na freagraí RFC 5780 a athraíonn IP/port.
- `port_sample_li`: na poirt mhapála a fhaightear ó cheangail sheicheamhacha iolracha, chun an chéim a thuar.

Filleann `NatClassifier::classify(&input)` `NatReport { nat, mapped, stride }`. Is é `stride` an chéim phort a tuaradh; nuair nach féidir é a thuar, is 0 é.

### Pacáistí STUN

Seasann `StunReq` do Binding Request; is iad na réimsí ná `tx_id` 12 bheart, `change_ip`, `change_port` agus `add_fingerprint`. Scríobhann `encode_to(&mut buf)` an pacáiste agus filleann sé a fhad; fíoraíonn `decode_from(pkt)` an magic cookie agus FINGERPRINT. Iompraíonn `StunResp` dhá chríochphointe roghnacha, `mapped` agus `other`, agus tá an comhéadan códaithe/díchódaithe mar an gcéanna.

### Mapáil port

- `MapRequest` + `MapProtocol`: gineann `encode_natpmp` iarratas NAT-PMP, agus gineann `encode_pcp` iarratas PCP.
- Anailísíonn `decode_natpmp_map` / `decode_pcp_map` an freagra chun `MapLease` nó `PcpMapResponse` a fháil.
- `renew_after_sec`: tugann sé am an athnuachana de réir théarma an léasa.

### Meastachán moille

Úsáideann `EwmaRtt` `record_ok(rtt_us)` chun samplaí rathúla a chomhcheangal (is é alpha 1/4); cuireann `record_fail(now_ns)` cúléalú easpónantúil chun fuarú a thosú; fiosraíonn `in_cooldown` an bhfuil sé fós ag fuarú.

Tógann `adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` p75 an RTT agus iolraíonn sé faoi 1.5 é, agus luíonn sé laistigh den raon tugtha; úsáidtear é mar mhoill fálaithe d'iarratais chomhthreomhara; nuair nach bhfuil aon sampla ann, filleann sé `fallback`.

### Crateanna gaolmhara

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec): léamh/scriosadh dénártha agus `Encode` / `Decode`.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): úsáideann sé torthaí an aicmithe chun straitéis tollta a roghnú.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): ionsamhlaíonn sé geata NAT 9-staid.
