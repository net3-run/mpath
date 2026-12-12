# ការគ្រប់គ្រងការច្រាសលើផ្លូវពហុ

ផ្តល់ការគ្រប់គ្រងការច្រាសដោយគ្មាន I/O គ្មាន allocation គ្មាន trait object សម្រាប់ផ្លូវ logic មួយៗ ៖ ទទួលបំណែក ACK, packet loss និង timeout ជា input ហើយផ្តល់ window, pacing និង send decision ជា output។ ពេលវេលាត្រូវបានជ្រាបពី caller ជា `Instant` ឧបករណ៍គ្រប់គ្រងមិន start timer ទេ។

ផ្លូវច្រើនក្នុងការភ្ជាប់មួយ មួយៗមាន instance ដាច់ដោយឡែក។ អាល់កោរីម ៤ ប្រភេទប្រើ `match` ធ្វើ static dispatch អាចប្តូរ in-place ពេលកំពុងដំណើរការ និងបត់ window, RTT, in-flight bytes និងស្ថានភាព pacing។

## ការប្រៀបធៀបសមត្ថភាព

${ ./bench/overview.md }

## ការប្រើប្រាស់ និង interface

```rust
//! ! បង្ហាញការ submit បំណែក ACK និង packet loss ការ consume send decision និងប្តូរ mode គ្រប់គ្រងការច្រាស in-place

use std::time::{Duration, Instant};

use mpath_cc::{AckSample, Congestion, CongestionConfig, CongestionMode, LossSample};

fn main() {
  let cfg = CongestionConfig::default();
  let now = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, now);

  // ជាន់ transport ប្រគល់បំណែក ACK ផ្លូវមួយដង
  cc.on_ack(AckSample {
    now,
    pkt_num: 1,
    acked_byte: 1_200,
    rtt: Duration::from_millis(20),
    ack_delay: Duration::ZERO,
    delivered: 1_200,
    delivered_time: now,
  });

  // scheduler សួរថាឥឡូវអាចផ្ញើបានទេ និង ceiling burst មួយដង
  let decision = cc.decision(now + Duration::from_millis(20));
  if decision.can_send {
    cc.on_sent(u64::from(decision.burst_byte_max));
  }

  // ប្តូរ mode in-place ពេលកំពុងដំណើរការ រក្សា window, RTT, in-flight bytes និងស្ថានភាព pacing
  let balanced = cc.switch_mode(CongestionMode::Balanced, now + Duration::from_millis(40));
  assert_eq!(balanced.to, CongestionMode::Balanced);

  // ព្រឹត្តិការណ៍ packet loss ធ្វើឱ្យ window របស់ Balanced ថយក្រោយ
  cc.on_loss(LossSample {
    now: now + Duration::from_millis(60),
    pkt_num: 2,
    lost_byte: 1_200,
    persistent: false,
  });

  // ពេលប្តូរម្តងទៀត បត់ window ដែលបានកាត់បន្ថយរួច មិនមែន slow start ឡើងវិញទេ
  let smooth = cc.switch_mode(CongestionMode::Smooth, now + Duration::from_millis(80));
  assert_eq!(smooth.to, CongestionMode::Smooth);
  assert_eq!(cc.snapshot().cwnd, smooth.cwnd);
}
```

### ការបង្កើត និងការប្តូរ

`Congestion::new(mode, cfg, now)` បង្កើត controller របស់ mode ដែលបានបង្គាច `with_default(cfg, now)` ប្រើ `Highspeed` `new_with_tuning` បង្គាចប៉ារ៉ាម៉ែត្យ engine ល្បឿនខ្ពស់បន្ថែម `from_core` រក្សាស្ថានភាពពី `CoreState` ដែលមានរួច។

`switch_mode(mode, now)` ប្តូរអាល់កោរីម in-place ហើយ return `SwitchEvent` ដែលមាន mode ចាស់, mode ថ្មី និង `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate` ដែលបានបត់។

`mode`, `cfg`, `tuning` / `set_tuning`, `core_ref` / `into_core` សម្រាប់សួរ ឬ migrate ស្ថានភាពខាងក្នុង។

### ព្រឹត្តិការណ៍ input

វាលរបស់ `AckSample` រួមមាន `now`, `pkt_num`, `acked_byte`, `rtt`, `ack_delay`, `delivered` និង `delivered_time` ។ `ack_delay` ត្រូវបានកាត់ចេញពី queuing delay។ `on_ack` submit ACK មួយដង `on_ack_with` / `on_ack_rate` អាចបន្ថែម rate sample បន្ថែម។

`persistent` របស់ `LossSample` បង្ហាញថា recovery round មួយនៅមិនទាន់សម្រេច។ `on_loss` submit packet loss `on_loss_detail(sample, repeat_loss)` ប្រើ `repeat_loss` ដាក់ label retransmitted packet បាត់ម្តងទៀត (LADR) ។ Packet loss ចម្រើនក្នុង recovery cooldown period មិនកាត់បន្ថយ window រាល់ដងទេ។

`on_timeout(now)` បំបែក byte ដែលកំពុងផ្ទេរ បង្គូនចុះដល់កម្រិតអង្កត់ ហើយវិសោធនឡើងវិញ។ `on_ecn_ce(now)` / `on_ecn_ce_cnt(now, cnt)` ដំណើរការសញ្ញាប្រមូលផ្តុំ ECN `refund_spurious_loss(byte)` ត្រលប់ការបាត់បង់ packet ដែលប្រមាណកុំ។

### ការចុះកម្ម និងការសួរលើការផ្ញើ

`on_sent(byte)` ចុះកម្ម byte ដែលបានប្រគល់ទៅ NIC ។ `on_sent_at(byte, now)` កត់ត្រាពេលផ្ញើរួមគ្នា សម្រាប់ការគណនា pacing ។ `on_overhead_at` ចុះកម្មបរិមាណផ្ញើរួម header overhead។

`decision(now)` return `SendDecision` ៖

- `can_send` ៖ in-flight bytes តិចជា window ដែរឬទេ។
- `pacing_delay` ៖ ត្រូវរង់ចាំប៉ុន្មានទើប pacing window មកហើយបើក។
- `cwnd`, `inflight` ៖ window បច្ចុប្បន្ន និង in-flight bytes។
- `burst_byte_max` ៖ ceiling របស់ burst មួយដង យក `min(ceiling កំណត់, cwnd)` ។ `Smooth` បង្ហោះបន្ថែមទៅ 8 KiB។ Caller ត្រូវយក min ជាមួយ MTU ផ្លូវ និង space ប្រើបានក្នុង send queue ផងដែរ។

`pto()` return ការប៉ាន់ស្មាន PTO (retransmission timeout) គឺមួយវិនាទីនៅពេលគ្មាន sample ។ `pacing_wait_for(byte, now)` return ពេលដែលត្រូវរង់ចាំសម្រាប់ផ្ញើ byte កម្រិតសាក់។

`snapshot()` return `CongestionSnapshot` រួមមាន `mode`, `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `queue_delay`, `loss_ppm` និង `state` ។ `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `state`, `loss_ppm` ផ្តល់ access សម្រាល។

### Mode

| Mode        | គំនិត                                                                              | ប្រើសម្រាប់                  |
| ----------- | ------------------------------------------------------------- | -------------------- |
| `Highspeed` | ប៉ាន់ bandwidth និង minimum RTT ប្តូរវិល ProbeBw និង probe ProbeRtt បង្ហោះ window  | ឯកសារធំ, backup              |
| `Smooth`    | យក queuing delay ទៅជិត target value ហើយ refresh baseline RTT ជារយៈ                 | បច្ចុប្បន្នភាព, video, game  |
| `Balanced`  | slow start, cubic growth, RFC 9438 loss backoff (beta = 0.7) និង recovery cooldown | default ទូទៅ                 |
| `Fixed`     | window ថេរ និង pacing rate ថេរ                                                     | link កំណត់, test កំណត់លទ្ធផល |

`Highspeed` adjust pacing ដោយផ្អែកលើ delivery bandwidth, gradient របស់ queuing delay និង slope របស់ loss rate។ នៅពេល queuing delay ត្រង់ 10 ms និងមិនកើន ដំណើរការដូច random loss ៖ window មិនផ្លាស់, pacing compensate ដល់ `bandwidth / (1 - loss rate)` ceiling +25%, loss ពិតៗត្រូវបាន fill ដោយ selective retransmission។ នៅពេល detect ISP token bucket shaping បាន lock rate ដែលវាស់ពិត ពេល limit ដាច់ probe ជា stage `2x → 4x → 8x`។

Queuing delay របស់ `Smooth` គឺ `rtt - min_rtt - ack_delay` ។ បើមិនបំពាន target ហើយ loss មិនធ្ងន់ទេ ឆ្លងកាត់ halve។ Baseline RTT ត្រូវបាន refresh ក្រោយ 60 វិនាទី window។ Ceiling burst មួយដង fixed 8 KiB។

`Fixed` មិនយកឥទ្ធិពល ACK និង loss ទៅលើ window ទេ គ្រាន់តែ update ស្ថិតិ។ Instance ថ្មីប្រើ fixed rate ក្នុង config ។ ពេល switch in ពេលកំពុងដំណើរការ ប្រើ pacing rate បច្ចុប្បន្ន។

### ការកំណត់

| វាល                  | តម្លៃ default | អត្ថន័យ                           |
| -------------------- | ----------- | ----------------------------- |
| `initial_cwnd`       | 12 000 byte   | window ដំបូង                      |
| `min_cwnd`           | 2 400 បាយត  | កម្រិតអង្កត់នៃបង្គូន                      |
| `max_cwnd`           | 64 MiB      | កម្រិតខាងលើនៃបង្គូន                      |
| `pacing_gain_ppm`    | 1 000 000     | gain pacing គិតជាមួយភាគរយនៃមួយលាន |
| `burst_byte_max`     | 64 KiB        | ceiling burst មួយដង               |
| `target_queue_delay` | 10 ms         | queuing delay ទៅសម្រាប់ `Smooth`  |

ក្នុង mode `Fixed` `pacing_gain_ppm` បង្ហាញ fixed pacing rate គិតជា byte/s មិនមែន gain។ `sanitized()` បង្ហោះ window និង target delay ឱ្យនៅក្នុង range ដែលសមស្រប។

### ការវាក្យយានសម្រាប់កូដ និងឧបករណ៍គណិត

`CongestionConfig`, `CongestionMode`, `CongestionState` និង `CongestionSnapshot` បរិបូរណ៍ [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) របស់ `Encode` និង `Decode`។ `Duration` ត្រូវបាន encode ជា microsecond `u64` mode និង state encode ជា `u8` ។ Enum value ដែលមិនបានកំណត់ return error។ `SendDecision` និង `HighspeedTuning` ប្រើតែ local មិនចូល wire format ទេ។

ម៉ូឌុល `num` ផ្តល់ `mul_div`、`mul_div_ppm`、`mul_div_ns`、`byte_per_sec` ដោយប្រើការគណនាចំនុចថេរ 64 ប៊ីត ដើម្បីជៀសវាងការចែក 128 ប៊ីតដោយសូហ្វវែរ។ ម៉ូឌុល `time` ផ្តល់ `micro`។ `MinMax` គឺជាតម្រងរកតម្លៃខ្លាំងតាមបង្អួចរអិលដែលមាន O(1)។ នៅពេលត្រូវការប៉ាន់ស្មានទទឹងក្រុមនៃការដឹកជញ្ជូនដោយខ្លួនឯង អាចប្រើ `DeliveryRateEstimator` ជាមួយ `RateSample`、`PktRateState` ដោយផ្ទាល់។

## រចនាបថេសភាពវាយតម្លៃសមត្ថភាព

${ ./bench/detail.md }
