# NAT વ્યવહાર-શૈલીનું વર્ગીકરણ અને STUN એન્કોડિંગ/ડિકોડિંગ

`mpath-nat` એ I/O વિનાની NAT નિર્ધારણ લાઇબ્રેરી છે: તે STUN ડિટેક્શન દ્વારા મળેલા મેપિંગ સરનામું 9 પ્રકારના NAT વ્યવહાર-શૈલીઓમાં ગોઠવે છે અને પોર્ટ ઑફસેટના આધારે સિમેટ્રિક NAT પૂર્વાનુમેય છે કે નહીં તેમજ સીધી હોલ-પ્યાન્ચિંગ શક્ય છે કે નહીં તે નક્કી કરે છે.

તે જ crateમાં RFC 5389 STUN બાઇન્ડિંગ પેકેટોનું એન્કોડિંગ/ડિકોડિંગ, NAT-PMP અને PCP પોર્ટ-મેપિંગ પેકેટોનું વિશ્લેષણ, તથા સમકાલીન ડિટેક્શન માટે પુનઃપ્રયોજ્ય EW

## ઉપયોગ અને ઇન્ટરફેસ

```rust
//! STUN બાઇન્ડિંગ મેસેજનું એન્કોડિંગ-ડિકોડિંગ અને NAT વર્તન વર્ગીકરણનું પ્રદર્શન.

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

  // વિનંતિ એન્કોડ કરીને પાછી વાંચો, FINGERPRINT અને ફીલ્ડ્સની સમાનતા ચકાસો
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // મેપિંગ સરનામું ધરાવતો પ્રતિભાવ બનાવો અને ડિકોડ કરો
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

  // અવલોકિત પરિણામોથી NAT વર્તન નક્કી કરો: મેપિંગ અપરિવર્તિત અને IP/પોર્ટ બદલવાનો પ્રતિભાવ મળ્યો નથી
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

સંપૂર્ણ કોડ [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs) તપસો.

### `NatType`

9 મૂલ્યો ધરાવતું એન્યુમેરેશન, RFC 5780 અને અનુમાનયોગ્ય પગલાંવાળા સિમેટ્રિક NAT ની સાથે સુસંગત:

- `OpenInternet`: સ્થાનિક જાહેર IP સરનામું અને મેપિંગ સરનામું સમાન છે.
- `NoPat`: જાહેર IP, પરંતુ પોર્ટને 1:1 રીતે ફેરવવામાં આવ્યું છે.
- `FullCone`, `Restricted`, `PortRestricted`: એન્ડપોઇન્ટ-સ્વતંત્ર મેપિંગ ધરાવતા કોનિક NAT, તફાવત ઇનબાઉન્ડ ફિલ્ટરિંગ શરતોમાં છે.
- `Symmetric`：મેપિંગ પોર્ટ ગંતવ્ય સરનામાં સાથે બદલાય છે, ઑફસેટ અનુમાન કરી શકાય તેવો નથી.
- `SymUdpFirewall`：માત્ર પહેલેથી નોંધાયેલ આઉટબાઉન્ડ રેકોર્ડ ધરાવતા ગંતવ્યને જ અનુમતિ આપે છે; મેપિંગ પોતે ગંતવ્ય સાથે બદલાતું નથી.
- `SymmetricEasyInc`, `SymmetricEasyDec`：પોર્ટ નિશ્ચિત ધન/ઋણ પગલાના ક્રમમાં વધે છે, જે અનુમાન કરી શકાય તેવું હોવાથી પોર્ટ સ્પ્રેઇંગ માટે ઉપયોગી છે.

નિર્ણય સહાયકો: `is_open`, `is_cone`, `is_easy_sym`, `is_symmetric`. સીરિયલાઇઝેશન માટે `as_u8` / `from_u8` વાપરે છે, `Encode` / `Decode` અમલમાં મૂકે છે.

### `NatClassifier`

`NatProbeInput` એક પ્રોબના તમામ કાચા અવલોકનો સ્વીકારે છે:

- `local_addr`: સ્થાનિક બાઈન્ડ થયેલું સરનામું.
- `mapped_primary`: મુખ્ય STUN એન્ડપોઇન્ટ દ્વારા નોંધાયેલું બાહ્ય સરનામું.
- `mapped_other`: એક જ સ્થાનિક socket થી બીજા STUN એન્ડપોઇન્ટને વિનંતી કરીને મળેલું મેપિંગ.
- `mapped_stun_li`: ક્વેરી ક્રમમાં નોંધાયેલા અનેક સ્વતંત્ર STUN મેપિંગ.
- `recv_change_ip_port`, `recv_change_port`: RFC 5780 IP બદલો/પોર્ટ બદલો પ્રતિસાદ પેકેટ પહોંચ્યું છે કે નહીં.
- `port_sample_li`: અનેક વાર ક્રમિક બાઈન્ડિંગથી મળેલા મેપિંગ પોર્ટ, સ્ટેપ અનુમાન કરવા માટે.

`NatClassifier::classify(&input)` `NatReport { nat, mapped, stride }` પરત કરે છે. `stride` અનુમાનિત પોર્ટ સ્ટેપ છે, અનુમાન ન થઈ શકે ત્યારે 0.

### STUN પેકેટ

`StunReq` Binding Request દર્શાવે છે, ફીલ્ડો 12 બાઇટ `tx_id`, `change_ip`, `change_port` અને `add_fingerprint` છે. `encode_to(&mut buf)` પેકેટ લખે છે અને લંબાઈ પરત કરે છે, `decode_from(pkt)` magic cookie અને FINGERPRINT ચકાસે છે. `StunResp` `mapped` અને `other` બે વૈકલ્પિક એન્ડપોઇન્ટ ધરાવે છે, એન્કોડ/ડિકોડ ઇન્ટરફેસ સમાન છે.

### પોર્ટ મેપિંગ

- `MapRequest` + `MapProtocol`: `encode_natpmp` NAT-PMP વિનંતી બનાવે છે, `encode_pcp` PCP વિનંતી બનાવે છે.
- `decode_natpmp_map` / `decode_pcp_map`: પ્રતિસાદ પાર્સ કરે છે, `MapLease` અથવા `PcpMapResponse` મેળવે છે.
- `renew_after_sec`: લીઝ અવધિ મુજબ નવીકરણ સમય આપે છે.

### વિલંબ અંદાજ

`EwmaRtt` `record_ok(rtt_us)` વડે સફળ નમૂનાઓને ફોલ્ડ કરે છે (alpha 1/4 છે), `record_fail(now_ns)` એક્સ્પોનેન્શિયલ બેકઓફ સાથે કૂલડાઉનમાં પ્રવેશે છે, `in_cooldown` કૂલડાઉનમાં હજી છે કે નહીં તે તપાસે છે.

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` RTT ના p75 ને 1.5 વડે ગુણી, આપેલા અંતરાલમાં મર્યાદિત કરે છે, સમાંતર વિનંતીઓ માટે હેજ વિલંબ તરીકે વાપરે છે; નમૂના ન હોય તો `fallback` પરત કરે છે.

### સંબંધિત crate

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec): બાઇનરી વાંચન-લેખન અને `Encode` / `Decode`.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): વર્ગીકરણ પરિણામોનો ઉપયોગ કરીને પંચિંગ વ્યૂહરચના પસંદ કરે છે.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): 9 સ્થિતિવાળું NAT ગેટવે સિમ્યુલેટ કરે છે.
