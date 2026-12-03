# බහුමාර්ග ඉතිරිතාව පාලනය

ලොජිකල් මාර්ගය සෑම එකකටම I/O නැත, අනුරැපණය නැත, trait වස්තූ නැත යන ඉතිරිතාව පාලනය සපයයි: ප්‍රතිචය, දත්ත පැකට් තුඩු වීම සහ තාක්ෂිත ඉලක්ක ආදානය කොට, කවුන්ඩුව, pacing සහ යැවීම නිර්ණය ප්‍රතිදානය කරයි. කාලය ක්‍රීයාකර්තා `Instant` ලෙස ආදානය කරන අතර, පාලකය හැරවුම්කරුවන් ආරම්භ නොකරයි.

එකම සම්බන්ධතාවයක බහු මාර්ග සෑම එකකටම ස්වාධීන ඉයන්ස්තූයක් තිබේ. අල්ගොරිතම හතර `match` වලින් ස්ථිතික වෙන් කිරීමෙන් භාවිතා කරන අතර, ධාවනයේදී මුහුදුදෙයින් මාරු කළ හැකි අතර කවුන්ඩුව, RTT, ගමන් කරන බයිට සහ pacing තත්ත්වය උරස් කරයි.

## කාර්යක්ෂමතා සංසන්දනය

${ ./bench/overview.md }

## භාවිතය සහ අතුරු මුහුණත

```rust
//! ප්‍රතිචය සහ දත්ත පැකට් තුඩු වීම ආදාන, යැවීම නිර්ණය භෝජනය කිරීම සහ මුහුදුදෙයින් ඉතිරිතාව පාලනය මෝඩය මාරු කිරීම පෙන්වයි.

use std::time::{Duration, Instant};

use mpath_cc::{AckSample, Congestion, CongestionConfig, CongestionMode, LossSample};

fn main() {
  let cfg = CongestionConfig::default();
  let now = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, now);

  // තැපැලය දර්ශන මට්ටම මාර්ග ප්‍රතිචය ආදානයක් වාර්තා කරයි
  cc.on_ack(AckSample {
    now,
    pkt_num: 1,
    acked_byte: 1_200,
    rtt: Duration::from_millis(20),
    ack_delay: Duration::ZERO,
    delivered: 1_200,
    delivered_time: now,
  });

  // සැලසුම්කරු දැනට යැවීමට ප්‍රමාණවත් ද යන්න සහ තනි තරම් ගණයේ උපරිම ඉරිදා ක්‍රියාදිය දර්ශනය කරයි
  let decision = cc.decision(now + Duration::from_millis(20));
  if decision.can_send {
    cc.on_sent(u64::from(decision.burst_byte_max));
  }

  // ධාවනයේදී මුහුදුදෙයින් මෝඩය මාරු කරයි, කවුන්ඩුව, RTT, ගමන් කරන බයිට සහ pacing තත්ත්වය රැකගනී
  let balanced = cc.switch_mode(CongestionMode::Balanced, now + Duration::from_millis(40));
  assert_eq!(balanced.to, CongestionMode::Balanced);

  // දත්ත පැකට් තුඩු වීම සිදුවීම Balanced කවුන්ඩුව ඉවත් වීමට හේතු කොටගනී
  cc.on_loss(LossSample {
    now: now + Duration::from_millis(60),
    pkt_num: 2,
    lost_byte: 1_200,
    persistent: false,
  });

  // නැවත මාරු කිරීමේදී අඩු කළ කවුන්ඩුව උරස් කරයි, නැවත මන්දගාමී ආරම්භයක් නොකරයි
  let smooth = cc.switch_mode(CongestionMode::Smooth, now + Duration::from_millis(80));
  assert_eq!(smooth.to, CongestionMode::Smooth);
  assert_eq!(cc.snapshot().cwnd, smooth.cwnd);
}
```

### නිර්මාණය සහ මාරුව

`Congestion::new(mode, cfg, now)` නියමිත මෝඩයේ පාලකයක් නිර්මාණය කරයි, `with_default(cfg, now)` `Highspeed` භාවිතා කරයි, `new_with_tuning` ඉහළ වේගය භිංගය පරාමිතිය අමතරව නියම කරයි, `from_core` පවතින `CoreState` ක්ෂේත්‍රයෙන් ප්‍රතිස්ථාපනය කරයි.

`switch_mode(mode, now)` මුහුදුදෙයින් අල්ගොරිතම මාරු කර `SwitchEvent` ආපසු ලබා දේ, ඊට පෙර මෝඩය, නව මෝඩය සහ උරස් කරන `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate` ඇතුළත් වේ.

`mode`, `cfg`, `tuning` / `set_tuning`, `core_ref` / `into_core` අභ්‍යන්ත්‍ර තත්ත්වය පරීක්ෂා හෝ මාරු කිරීමට භාවිතා කෙරේ.

### සිදුවීම් ආදානය

`AckSample` ක්ෂේත්‍ර `now`, `pkt_num`, `acked_byte`, `rtt`, `ack_delay`, `delivered` සහ `delivered_time` ඇතුළත් වේ; `ack_delay` පේර ටොප් වලින් අඩු කෙරේ. `on_ack` තනි ප්‍රතිචයක් ඉදිරිපත් කරයි, `on_ack_with` / `on_ack_rate` අමතර වේග ආදාන එක් කළ හැක.

`LossSample` හි `persistent` ප්‍රතිස්ථාපන චක්‍රයක් තවමත් නිවැරදි නොවන බව දර්ශනය කරයි. `on_loss` දත්ත පැකට් තුඩු වීම ඉදිරිපත් කරයි, `on_loss_detail(sample, repeat_loss)` `repeat_loss` වලින් නැවත යවන පැකට් නැවත තුඩු වීම (LADR) නිවැරදි කරයි; ප්‍රතිස්ථාපන ශීතකාල ආරව්වේදී නැවත නැවත තුඩු වන පැකට් නැවත නැවත කවුන්ඩුව අඩු නොකරයි.

`on_timeout(now)` ගමන් කරන බයිට හිස් කරයි, කවුන්ඩුව උතුරු මට්ටමට පහතට වැටේ සහ නැවත ගවේෂණය කරයි. `on_ecn_ce(now)` / `on_ecn_ce_cnt(now, cnt)` ECN ඉතිරිතාව සලකුණු සැකසුම, `refund_spurious_loss(byte)` වැරදි තුඩු වීම ආපසු ලබා දේ.

### යැවීම ලියාපදිංචිය සහ පරීක්ෂා

`on_sent(byte)` නෙට්වර්ක කාර්තට ලබා දෙන බයිට ගණන ලියාපදිංචි කරයි; `on_sent_at(byte, now)` යැවීම කාලය සමඟ සටහන් කර pacing ගණනය සඳහා; `on_overhead_at` ශීර්ෂක වියදම් ඇතුළත් යැවීම ප්‍රමාණය ලියාපදිංචි කරයි.

`decision(now)` `SendDecision` ආපසු ලබා දේ:

- `can_send`: ගමන් කරන බයිට කවුන්ඩුවට වඩා අඩු ද යන්න.
- `pacing_delay`: ඊළඟ pacing කාල කවුන්ඩුව විවෘත වීමට තවත් බලා සිටිය යුතු කාලය.
- `cwnd`, `inflight`: දැනට වූ කවුන්ඩුව සහ ගමන් කරන බයිට.
- `burst_byte_max`: තනි ඉරිදා ක්‍රියාදිය උපරිමය, `min(සැකසුම් උපරිමය, cwnd)` ලෙස ගනී; `Smooth` තව අවම කර 8 KiB දක්වා සීමා කරයි. ක්‍රීයාකර්තා මාර්ග MTU සහ යැවීම ට්‍රේ කුටි වැටුර සමඟ අවමය ගත යුතුය.

`pto()` නැවත යැවීම තාක්ෂිත අනුමානය ආපසු ලබා දේ, ආදාන නොමැති විට එක තත්පරයකි; `pacing_wait_for(byte, now)` නියමිත බයිට ගණන යැවීමට බලා සිටිය යුතු කාලය ආපසු ලබා දේ.

`snapshot()` `CongestionSnapshot` ආපසු ලබා දේ, `mode`, `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `queue_delay`, `loss_ppm` සහ `state` ඇතුළත් වේ. `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `state`, `loss_ppm` සුපිහිටි ප්‍රවේශය සපයයි.

### මෝඩ

| මෝඩ         | අදහස                                                                                                        | භාවිතය                           |
| ----------- | ------------------------------------------------------------- | -------------------- |
| `Highspeed` | භාවිත වේගය සහ අවම RTT අනුමානය, ProbeBw චක්‍රය සහ ProbeRtt කවුන්ඩුව අඩු ගවේෂණය                               | විශාල ගොනු, පිටපත්               |
| `Smooth`    | පේර ටොප් මූලික අගයට ළඟා වීම, නිතිපිතී ආශ්‍රිත RTT අප්ඩේට්                                                   | පසුබින අප්ඩේට්, වීඩියෝ, ක්‍රීඩා  |
| `Balanced`  | මන්දගාමී ආරම්භය, ඝන ඉරිදා වර්ධනය, RFC 9438 දත්ත පැකට් තුඩු වීම ඉවත් වීම (beta = 0.7) සහ ප්‍රතිස්ථාපන ශීතකාල | වින්දිත පොදු                     |
| `Fixed`     | නියත කවුන්ඩුව සහ නියත pacing වේගය                                                                           | සීමිත සම්බන්ධතා, නිශ්චිත පරීක්ෂා |

`Highspeed` ලබා දෙන වේගය, පේර ටොප් අනුපාතය සහ දත්ත පැකට් තුඩු වීම ඝාතය සමඟ pacing සකසයි. පේර ටොප් 10 ms අඩු සහ ඉහළ නොයන විට අහඹු දත්ත පැකට් තුඩු වීම ලෙස සැලකේ: කවුන්ඩුව වෙනස් නොවේ, pacing `වේගය / (1 - තුඩු වීම අනුපාතය)` දක්වා පූරණය කරයි, උපරිමය +25%, තාත්වික තුඩු වීම තෝරා නැවත යැවීමෙන් පූරණය කරයි. ISP ටෝකන් බක්කට් කපා දැමීම හඳුනා ගැනීමෙන් පසු මැනූ වේගය ඔබ්බට තබයි, වේග සීමාව ඉවත් වන විට `2x → 4x → 8x` පඩි ඝාතයෙන් ගවේෂණය කරයි.

`Smooth` හි පේර ටොප් `rtt - min_rtt - ack_delay` වේ, සීමාව ඉක්මවා නොයන සහ දත්ත පැකට් තුඩු වීම නරක වී නොයන විට අර්ධ කිරීම ප්‍රමාණය කරයි; ආශ්‍රිත RTT 60 තත්පර කවුන්ඩුව පසුව අප්ඩේට් කරයි. තනි ඉරිදා ක්‍රියාදිය උපරිමය නියත 8 KiB.

`Fixed` ප්‍රතිචය සහ දත්ත පැකට් තුඩු වීමේ කවුන්ඩුවට ඇති බලපෑම නොසලකා සිටී, සංඛ්‍යාන පමණක් අප්ඩේට් කරයි; නව ඉයන්ස්තූය සැකසුමේ නියත වේගය භාවිතා කරයි, ධාවනයේදී ඇතුළත් වන විට දැනට වූ pacing වේගය ආරක්ෂා කරගනී.

### සැකසුම

| ක්ෂේත්‍රය            | වින්දිත අගය | අර්ථය                              |
| -------------------- | ----------- | ----------------------------- |
| `initial_cwnd`       | 12 000 බයිට | ආරම්භක කවුන්ඩුව                    |
| `min_cwnd`           | 2 400 බයිට  | කවුන්ඩුව උතුරු මට්ටම               |
| `max_cwnd`           | 64 MiB      | කවුන්ඩුව උපරිම මට්ටම               |
| `pacing_gain_ppm`    | 1 000 000   | pacing ලාභය, මිලියනයකින් එකක් ඒකකය |
| `burst_byte_max`     | 64 KiB      | තනි ඉරිදා ක්‍රියාදිය උපරිමය        |
| `target_queue_delay` | 10 ms       | `Smooth` හි ඉලක්ක පේර ටොප්         |

`Fixed` මෝඩයේදී `pacing_gain_ppm` නියත pacing වේගය නිරූපණය කරයි, ඒකකය තත්පරයකට බයිට, ලාභය නොවේ. `sanitized()` කවුන්ඩුව සහ ඉලක්ක පේර ටොප් යුක්තිසහිත පරාසයට සීමා කරයි.

### කෝඩිං/ඩිකෝඩිං සහ සංඛ්‍යා උරන

`CongestionConfig`, `CongestionMode`, `CongestionState` සහ `CongestionSnapshot` [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) හි `Encode` සහ `Decode` සකසයි. `Duration` මයික්‍රො තත්පර `u64` ලෙස කෝඩිං කරයි, මෝඩ සහ තත්ත්වය `u8` ලෙස කෝඩිං කරයි; නිර්විණිත එනම් අගය විද්‍යුත් ආපසු ලබා දේ. `SendDecision` සහ `HighspeedTuning` ස්ථානීය භාවිතයට පමණි, රේඛා ආකෘතියට ඇතුළත් නොවේ.

`num` මොඩියුලය `mul_div`, `mul_div_ppm`, `mul_div_ns`, `byte_per_sec` සපයයි; එය 64-bit ස්ථාවර-ලක්ෂ්‍ය ගණනය භාවිතා කර මෘදුකාංග 128-bit බෙදීම වළක්වයි. `time` මොඩියුලය `micro` සපයයි; `MinMax` යනු O(1) ලිස්සන කවුළු අන්ත පෙරහනකි. බෙදාහැරීමේ කලාප පළල ඔබම ඇස්තමේන්තු කිරීමට අවශ්‍ය වූ විට, `DeliveryRateEstimator` සහ `RateSample`, `PktRateState` සෘජුවම භාවිතා කළ හැක.

## කාර්යක්ෂමතා ඇගයීම් විස්තර

${ ./bench/detail.md }
