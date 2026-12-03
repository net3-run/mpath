# મલ્ટી-પાઠ ત્રાસ નિયંત્રણ

દરેક લોજિકલ પાઠ માટે I/O-મુક્ત, ફાળવણી-મુક્ત અને trait-આઇટમ-મુક્ત ત્રાસ નિયંત્રણ પૂરું પાડે છે: પુષ્ટિ, પેકેટ ખોટ અને સમયસીમા નમૂના આદાન, વિંડો, pacing અને પ્રેરણ નિર્ણય નિષ્કાસ. સમય કૉલર દ્વારા `Instant` તરીકે પાઠવવામાં આવે છે, નિયંત્રક ટાઇમર શરૂ કરતું નથી.

એક જ કનેક્શનની અનેક પાઠો દરેક સ્વતંત્ર ઇન્સ્ટન્સ ધરાવે છે. ચારેય એલ્ગોરિધમો `match` દ્વારા સ્થિતિક વિતરણ કરે છે, ચાલુ રહેતાં સ્થળે મોડ બદલી શકાય અને વિંડો, RTT, પ્રવર્તિત બાઇટ્સ અને pacing અવસ્થા વારસામાં લઈ શકાય.

## પ્રદર્શન સરખામણી

${ ./bench/overview.md }

## વપરાશ અને ઇન્ટરફેસ

```rust
//! પુષ્ટિ અને ખોટ નમૂના મોકલવા, પ્રેરણ નિર્ણય વાપરવા અને સ્થળે ત્રાસ નિયંત્રણ મોડ બદલવાની ડેમો.

use std::time::{Duration, Instant};

use mpath_cc::{AckSample, Congestion, CongestionConfig, CongestionMode, LossSample};

fn main() {
  let cfg = CongestionConfig::default();
  let now = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, now);

  // ટ્રાન્સપોર્ટ સ્તરે એક પાઠ પુષ્ટિ નમૂનો મોકલે છે
  cc.on_ack(AckSample {
    now,
    pkt_num: 1,
    acked_byte: 1_200,
    rtt: Duration::from_millis(20),
    ack_delay: Duration::ZERO,
    delivered: 1_200,
    delivered_time: now,
  });

  // શેડ્યૂલર પૂછે છે કે હાલમાં પ્રેરણ શક્ય છે કે નહીં અને એક બેચ અભિલમ્બ મર્યાદા
  let decision = cc.decision(now + Duration::from_millis(20));
  if decision.can_send {
    cc.on_sent(u64::from(decision.burst_byte_max));
  }

  // ચાલુ રહેતાં સ્થળે મોડ બદલો, વિંડો, RTT, પ્રવર્તિત બાઇટ્સ અને pacing અવસ્થા સ્થિર રાખે
  let balanced = cc.switch_mode(CongestionMode::Balanced, now + Duration::from_millis(40));
  assert_eq!(balanced.to, CongestionMode::Balanced);

  // ખોટ ઘટના થાય તો Balanced વિંડો સ્થળ છોડે
  cc.on_loss(LossSample {
    now: now + Duration::from_millis(60),
    pkt_num: 2,
    lost_byte: 1_200,
    persistent: false,
  });

  // ફરી બદલ્યા પછી ઘટાડાયેલ વિંડો વારસામાં લે છે, ફરી ધીમી શરૂઆત નથી
  let smooth = cc.switch_mode(CongestionMode::Smooth, now + Duration::from_millis(80));
  assert_eq!(smooth.to, CongestionMode::Smooth);
  assert_eq!(cc.snapshot().cwnd, smooth.cwnd);
}
```

### રચના અને ચલણ

`Congestion::new(mode, cfg, now)` આપેલા મોડનો નિયંત્રક બનાવે છે, `with_default(cfg, now)` `Highspeed` વાપરે છે, `new_with_tuning` હાઈ-સ્પીડ એન્જિન પેરામીટર વધારામાં સૂચવે છે, `from_core` અગાઉના `CoreState` થી પુનઃસ્થાપિત કરે છે.

`switch_mode(mode, now)` સ્થળે એલ્ગોરિધમ બદલે છે અને `SwitchEvent` પરત કરે છે, જેમાં પુરો મોડ, નવો મોડ અને વારસામાં લીધેલા `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate` અનુરૂપ છે.

`mode`, `cfg`, `tuning` / `set_tuning`, `core_ref` / `into_core` આંતરિક અવસ્થા મેળવવા કે સ્થાનંતર માટે વપરાય છે.

### ઘટના આદાન

`AckSample` ના ફીલ્ડમાં `now`, `pkt_num`, `acked_byte`, `rtt`, `ack_delay`, `delivered` અને `delivered_time` સામેલ છે; `ack_delay` કતાર વિલંબમાંથી બાદ કરવામાં આવે છે. `on_ack` એક પુષ્ટિ મોકલે છે, `on_ack_with` / `on_ack_rate` વધારાના ઝડપ નમૂના સાથે મોકલી શકાય.

`LossSample` નો `persistent` એક રિકવરી રાઉન્ડ હજુ ઠીક ન થઈ હોવાની સ્થિતિ દર્શાવે છે. `on_loss` ખોટ મોકલે છે, `on_loss_detail(sample, repeat_loss)` `repeat_loss` વડે ફરી પ્રેરિત પેકેટ ફરી ખોટ થયાની (LADR) ઓળખ કરે છે; રિકવરી કૂલ-ડાઉન કેલમાં વારંવાર થતું ખોટ વારંવાર વિંડો ઘટાડતું નથી.

`on_timeout(now)` પ્રવર્તિત બાઇટ્સ સાફ કરે છે, વિંડો ન્યૂનતમ સુધી ઘટાડે છે અને ફરી પ્રોબ શરૂ કરે છે. `on_ecn_ce(now)` / `on_ecn_ce_cnt(now, cnt)` ECN ત્રાસ ચિહ્ન સંભાળે છે, `refund_spurious_loss(byte)` ભૂલથી ઓળખાયેલા ખોટ પાછાં મેળવે છે.

### પ્રેરણ નોંધણી અને પૂછપરછ

`on_sent(byte)` નેટકાર્ડને આપેલા બાઇટ્સની સંખ્યા નોંધે છે; `on_sent_at(byte, now)` સાથે પ્રેરણ સમય નોંધે છે, pacing ગણતરી માટે; `on_overhead_at` હેડર ઓવરહેડ સહિત પ્રેરિત માત્રા નોંધે છે.

`decision(now)` `SendDecision` પરત કરે છે:

- `can_send`: પ્રવર્તિત બાઇટ્સ વિંડોથી ઓછા છે કે નહીં.
- `pacing_delay`: નેક્સ્ટ pacing સમય-વિંડો ખૂલવામાં કેટલું વધારે રાહ જોવી પડશે.
- `cwnd`, `inflight`: વર્તમાન વિંડો અને પ્રવર્તિત બાઇટ્સ.
- `burst_byte_max`: એક અભિલમ્બની મર્યાદા, `min(કોન્ફિગ મર્યાદા, cwnd)` લેવાય; `Smooth` તેને વધુ સખ્ત કરીને 8 KiB સુધી ઘટાડે છે. કૉલરે પાઠ MTU અને પ્રેરણ કતાર બાકીના માંથી પણ ન્યૂનતમ લેવું પડે.

`pto()` રિટ્રાન્સમિશન ટાઇમઆઉટ અંદાજ પરત કરે છે, નમૂનો ન હોય ત્યારે એક સેકન્ડ; `pacing_wait_for(byte, now)` નિર્દિષ્ટ બાઇટ્સ પ્રેરવા માટે કેટલો સમય રાહ જોવી પડે તે પરત કરે છે.

`snapshot()` `CongestionSnapshot` પરત કરે છે, જેમાં `mode`, `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `queue_delay`, `loss_ppm` અને `state` સામેલ છે. `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `state`, `loss_ppm` ઝડપી ઍક્સેસ પ્રદાન કરે છે.

### મોડ

| મોડ         | વિચાર                                                                                   | ઉપયોગ                          |
| ----------- | ------------------------------------------------------------- | -------------------- |
| `Highspeed` | બેન્ડવિદ્થત અને ન્યૂનતમ RTT અંદાજ, ProbeBw રોટેશન અને ProbeRtt વિંડો ઘટાડવાની પ્રોબ     | મોટા ફાઇલ, બેકઅપ               |
| `Smooth`    | કતાર વિલંબ ટાર્ગેટ મૂલ્યની તરફ લઈ જાય, આવર્તી રીતે બેઝલાઇન RTT અપડેટ                    | બેકગ્રાઉન્ડ અપડેટ, વીડિયો, ગેમ |
| `Balanced`  | ધીમી શરૂઆત, ઘનાકાર વૃદ્ધિ, RFC 9438 ખોટ પર વિંડો ઘટાડો (beta = 0.7) અને રિકવરી કૂલ-ડાઉન | ડિફૉલ્ટ સામાન્ય                |
| `Fixed`     | સ્થિર વિંડો અને સ્થિર pacing ઝડપ                                                        | સીમિત લિંક, નિશ્ચિત પરીક્ષણ    |

`Highspeed` ડિલિવર્ડ બેન્ડવિદ્થત, કતાર વિલંબ ગ્રેડિયન્ટ અને ખોટ ઢાળના સંયોજનથી pacing સમાયોજિત કરે છે. કતાર વિલંબ 10 ms નીચે હોય અને વધતું ન હોય ત્યારે રેન્ડમ ખોટ તરીકે સંભાળે છે: વિંડો અસર્યાસકારી, pacing `બેન્ડવિદ્થત / (1 - ખોટ દર)` સુધી સંભાળ, મર્યાદા +25%, ખરો ખોટ સિલેક્ટિવ રિટ્રાન્સમિશનથી પૂરો થાય છે. ISP ટોકન-બકેટ કલિંગ ઓળખાય એમ વાસ્તવિક ઝડપ લૉક થાય, ડેટારેટ હટાવ્યા પછી `2x → 4x → 8x` સ્ટેઈર પ્રોબ કરાય છે.

`Smooth` માં કતાર વિલંબ `rtt - min_rtt - ack_delay` છે, લિમિટથી વધે ન હોય અને ખોટ વધુ ઘટાડે ન હોય ત્યારે અર્ધા થવાનો છૂટ મળે; બેઝલાઇન RTT 60 સેકન્ડ વિંડો પછી અપડેટ થાય છે. એક અભિલમ્બની મર્યાદા 8 KiB સ્થિર છે.

`Fixed` પુષ્ટિ અને ખોટના વિંડો પર પ્રભાવ નિઃપ્રભાવ લે છે, ફક્ત આંકડા અપડેટ કરે છે; નવો ઇન્સ્ટન્સ કોન્ફિગમાં આપેલો સ્થિર ઝડપ વાપરે છે, ચાલુ રહેતાં ચલે ત્યારે વર્તમાન pacing ઝડપ જળવ રાખે છે.

### કોન્ફિગ્યુરેશન

| ફીલ્ડ                | ડિફૉલ્ટ મૂલ્ય | અર્થ                            |
| -------------------- | ----------- | ----------------------------- |
| `initial_cwnd`       | 12 000 બાઇટ   | પ્રારંભિક વિંડો                 |
| `min_cwnd`           | 2 400 બાઇટ    | વિંડો ન્યૂનતમ                   |
| `max_cwnd`           | 64 MiB        | વિંડો મહત્તમ                    |
| `pacing_gain_ppm`    | 1 000 000     | pacing વધારો, એકમ લાખ-માં-એક    |
| `burst_byte_max`     | 64 KiB        | એક અભિલમ્બ મર્યાદા              |
| `target_queue_delay` | 10 ms         | `Smooth` નું ટાર્ગેટ કતાર વિલંબ |

`Fixed` મોડમાં `pacing_gain_ppm` સ્થિર pacing ઝડપ દર્શાવે છે, એકમ બાઇટ પ્રતિ સેકન્ડ છે, વધારો નહીં. `sanitized()` વિંડો અને ટાર્ગેટ વિલંબને યોગ્ય શ્રેણીમાં સીમાબદ્ધ કરે છે.

### એન્કોડિંગ/ડિકોડિંગ અને સંખ્યાત્મક સાધનો

`CongestionConfig`, `CongestionMode`, `CongestionState` અને `CongestionSnapshot` [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) નું `Encode` અને `Decode` અમલ કરે છે. `Duration` માઇક્રોસેકન્ડ `u64` તરીકે એન્કોડ થાય, મોડ અને અવસ્થા `u8` તરીકે; વ્યાખ્યાયિત ન હોય એવા એનમ મૂલ્યો ભૂલ પરત કરે છે. `SendDecision` અને `HighspeedTuning` ફક્ત લોકલ ઉપયોગ માટે છે, લાઇન ફોર્મેટમાં ન આવે.

`num` મોડ્યુલ `mul_div`, `mul_div_ppm`, `mul_div_ns`, `byte_per_sec` પૂરું પાડે છે, 64-બિટ ફિક્સ્ડ-પોઈન્ટ ગણતરી વાપરીને સોફ્ટવેર 128-બિટ ભાગાકાર ટાળે છે; `time` મોડ્યુલ `micro` પૂરું પાડે છે; `MinMax` એ O(1) સ્લાઈડિંગ વિંડો અંતમૂલ્ય ફિલ્ટર છે. ડિલિવરી બેન્ડવિડ્થની ગણતરી સ્વયં કરવી હોય તો, સીધો `DeliveryRateEstimator` અને `RateSample`, `PktRateState` નો ઉપયોગ કરી શકાય.

## પ્રદર્શન મૂલ્યાંકન વિગત

${ ./bench/detail.md }
