# Multi-path Congestion Control

Logical path တစ်ခုချင်းစီအတွက် I/O မပါဝင်၊ allocation မပါဝင်၊ trait object မပါဝင်သော congestion control ပေးစွမ်းသည် - ACK၊ packet loss နှင့် timeout sample များကို input အဖြစ်လက်ခံပြီး window၊ pacing နှင့် send decision ကို output အဖြစ်ပေးပို့သည်။ အချိန်ကို caller က `Instant` ဖြင့်ပို့ပေးပြီး controller က timer မဖွင့်ပါ။

Connection တစ်ခုပေါ်ရှိ path များသည် instance တစ်ခုချင်းစီကိုသီးခြားခွဲဝေယူဆိးသည်။ Algorithm လေးမျိုးကို `match` ဖြင့် static dispatch လုပ်ပြီး runtime တွင် in-place ပြောင်းလဲနိုင်ကာ window၊ RTT၊ in-flight bytes နှင့် pacing state ကိုဆက်ခံနိုင်သည်။

## Performance နှိုင်းယှဉ်ချက်

${ ./bench/overview.md }

## အသုံးပြုမှုနှင့် API

```rust
//! ACK နှင့် packet loss sample submit လုပ်ခြင်း၊ send decision consume လုပ်ခြင်းနှင့် in-place congestion control mode ပြောင်းလဲခြင်းကိုသက်ဆင်းပြသည်။

use std::time::{Duration, Instant};

use mpath_cc::{AckSample, Congestion, CongestionConfig, CongestionMode, LossSample};

fn main() {
  let cfg = CongestionConfig::default();
  let now = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, now);

  // Transport layer က path ACK sample တစ်ကြိမ်ကို report လုပ်သည်
  cc.on_ack(AckSample {
    now,
    pkt_num: 1,
    acked_byte: 1_200,
    rtt: Duration::from_millis(20),
    ack_delay: Duration::ZERO,
    delivered: 1_200,
    delivered_time: now,
  });

  // Scheduler ကလက်ရှိပို့နိုင်/မနိုင်နှင့် single-burst upper limit ကို query လုပ်သည်
  let decision = cc.decision(now + Duration::from_millis(20));
  if decision.can_send {
    cc.on_sent(u64::from(decision.burst_byte_max));
  }

  // Runtime တွင် in-place ဖြင့် mode ပြောင်းလဲပြီး window၊ RTT၊ in-flight bytes နှင့် pacing state ကိုထိန်းသိမ်းထားသည်
  let balanced = cc.switch_mode(CongestionMode::Balanced, now + Duration::from_millis(40));
  assert_eq!(balanced.to, CongestionMode::Balanced);

  // Packet loss event ဖြစ်ပေါ်သောအခါ Balanced window ကို back off လုပ်သည်
  cc.on_loss(LossSample {
    now: now + Duration::from_millis(60),
    pkt_num: 2,
    lost_byte: 1_200,
    persistent: false,
  });

  // ထပ်မံပြောင်းလဲသောအခါ reduced window ကိုဆက်ခံပြီး slow start ကိုပြန်လည်မစတင်ပါ
  let smooth = cc.switch_mode(CongestionMode::Smooth, now + Duration::from_millis(80));
  assert_eq!(smooth.to, CongestionMode::Smooth);
  assert_eq!(cc.snapshot().cwnd, smooth.cwnd);
}
```

### Construction နှင့် Mode Switch

`Congestion::new(mode, cfg, now)` ကသတ်မှတ်ထားသော mode အတွက် controller ဖန်တီးသည်၊ `with_default(cfg, now)` သည် `Highspeed` ကိုအသုံးပြုပြီး၊ `new_with_tuning` သည် high-speed engine parameters များကိုထပ်မံသတ်မှတ်နိုင်ကာ၊ `from_core` သည် existing `CoreState` မှပြန်လည်ထူထောင်သည်။

`switch_mode(mode, now)` သည် in-place ဖြင့် algorithm ကိုအစားထိုးပြီး `SwitchEvent` ကိုပြန်သက်ရောက်သည်၊ ၎င်းတွင် old mode၊ new mode နှင့်ဆက်ခံထားသော `cwnd`၊ `ssthresh`၊ `srtt`၊ `min_rtt`၊ `inflight`၊ `pacing_rate` များပါဝင်သည်။

`mode`၊ `cfg`၊ `tuning` / `set_tuning`၊ `core_ref` / `into_core` တို့ကို internal state ကို query သို့မဟုတ် migrate လုပ်ရန်အသုံးပြုသည်။

### Event Inputs

`AckSample` ၏ field များမှာ `now`၊ `pkt_num`၊ `acked_byte`၊ `rtt`၊ `ack_delay`၊ `delivered` နှင့် `delivered_time` တို့ဖြစ်ပြီး၊ `ack_delay` ကို queuing delay မှလျှော့ချသည်။ `on_ack` သည် ACK တစ်ကြိမ်ကို submit လုပ်ပြီး၊ `on_ack_with` / `on_ack_rate` သည် additional rate sample များကိုထည့်နိုင်သည်။

`LossSample` ၏ `persistent` သည် recovery round တစ်ခုတွင်အဆင်ပြေမရဆဲဖြစ်ကြောင်းပြသည်။ `on_loss` သည် packet loss ကို submit လုပ်ပြီး၊ `on_loss_detail(sample, repeat_loss)` သည် `repeat_loss` ဖြင့် retransmitted packet ကထပ်မံလစ်ကြောင်း (LADR) မှတ်သားသည်။ Recovery cooldown period အတွင်းထပ်မံလစ်မှုများသည် window ကိုထပ်မံလျှော့ချမည်မဟုတ်ပါ။

`on_timeout(now)` သည် in-flight bytes များကိုပယ်ဖျက်ပြီး window ကို lower bound ပေါ်သို့လျှော့ချကာ probe ပြန်လည်စတင်သည်။ `on_ecn_ce(now)` / `on_ecn_ce_cnt(now, cnt)` သည် ECN congestion mark များကိုprocess လုပ်ပြီး၊ `refund_spurious_loss(byte)` သည် spurious loss ကိုပြန်လည်ပေးအပ်သည်။

### Send Registration နှင့် Query

`on_sent(byte)` သည် NIC သို့ပေးအပ်သော byte အရေအတွက်ကို register လုပ်ပြီး၊ `on_sent_at(byte, now)` သည် send timestamp ကိုလည်းတွဲစံတင်မှတ်တမ်းတင်ကာ pacing calculation အတွက်အသုံးပြုသည်။ `on_overhead_at` သည် header overhead ပါဝင်သော send volume ကို register လုပ်သည်။

`decision(now)` သည် `SendDecision` ကိုပြန်သက်ရောက်သည် -

- `can_send` - in-flight bytes သည် window ထက်နည်းတော့မလား။
- `pacing_delay` - နောက်ပိုင်း pacing time window ဖွင့်ရန်မည်မျှစောင့်ရမလဲ။
- `cwnd`၊ `inflight` - လက်ရှိ window နှင့် in-flight bytes။
- `burst_byte_max` - single-burst upper limit၊ `min(configured limit, cwnd)` ကိုယူသည်။ `Smooth` သည် 8 KiB အထိပိုမိုသေချာစေသည်။ Caller က path MTU နှင့် send queue remaining capacity နှင့်အနည်းဆုံးတန်ဖိုးကိုယူနေသေးရသည်။

`pto()` သည် retransmission timeout estimate ကိုပြန်သက်ရောက်ပြီး၊ sample မရှိပါက ၁ စက္ကန့်ဖြစ်သည်။ `pacing_wait_for(byte, now)` သည်သတ်မှတ်ထားသော byte အရေအတွက်ပို့ရန်စောင့်ရမည့်အချိန်ကိုပြန်သက်ရောက်သည်။

`snapshot()` သည် `CongestionSnapshot` ကိုပြန်သက်ရောက်ပြီး၊ `mode`、`cwnd`、`ssthresh`、`srtt`、`min_rtt`、`inflight`、`pacing_rate`、`queue_delay`、`loss_ppm` နှင့် `state` များပါဝင်သည်။ `cwnd`、`ssthresh`、`srtt`、`min_rtt`、`inflight`、`pacing_rate`、`state`、`loss_ppm` တို့အတွက် quick access ပေးထားသည်။

### Modes

| Mode        | ဆိုရင်းအကျိုး                                                                                                    | အသုံးပြုရာ                                 |
| ----------- | ------------------------------------------------------------- | -------------------- |
| `Highspeed` | Bandwidth နှင့် minimum RTT ကို estimate လုပ်ပြီး ProbeBw rotation နှင့် ProbeRtt window reduction probe လုပ်သည် | ဂဏန်းကြီး file၊ backup                     |
| `Smooth`    | Queue delay ကို target value ပေါ်သို့နည်းနည်းနီးစေပြီး baseline RTT ကို周期မရှိမရှိ refresh လုပ်သည်              | Background update၊ video၊ game             |
| `Balanced`  | Slow start၊ cubic growth၊ RFC 9438 loss backoff (beta = 0.7) နှင့် recovery cooldown                             | Default general purpose                    |
| `Fixed`     | Fixed window နှင့် fixed pacing rate                                                                             | Bandwidth-limited link၊ deterministic test |

`Highspeed` သည် delivered bandwidth၊ queue delay gradient နှင့် loss slope ကိုစုစည်း၍ pacing ကို adjust လုပ်သည်။ Queue delay သည် 10 ms ထက်နည်းပြီးမတိုးနေပါက random loss အဖြစ်process လုပ်သည် - window မရွေ့၊ pacing ကို `bandwidth / (1 - loss_rate)` အထိ compensate လုပ်ပြီး upper limit +25%။ အမှန်တကယ်လစ်သော packet များကို selective retransmission ဖြင့်ဖြည့်စွက်သည်။ ISP token bucket clipping ကိုရှာမတွေ့ပါက measured rate ကို lock လုပ်ပြီး rate limit ဖြေလာသောအခါ `2x → 4x → 8x` ပါဆင့်စနစ်ဖြင့် probe လုပ်သည်။

`Smooth` ၏ queue delay သည် `rtt - min_rtt - ack_delay` ဖြစ်ပြီး၊ threshold မကျော်လွှားခြင်းနှင့် loss မပိုဆိုးခြင်းတွင် halving ကို skip လုပ်သည်။ Baseline RTT ကို ၆၀ စက္ကန့် window မြောက်တွင် refresh လုပ်သည်။ Single-burst upper limit သည် 8 KiB ပုံသေဖြစ်သည်။

`Fixed` သည် ACK နှင့် packet loss ၏ window အပေါ်သက်ရောက်မှုကိုမစဉ်းစားဘဲ statistics များကိုသာ update လုပ်သည်။ Instance အသစ်ဖန်တီးသောအခါ configured fixed rate ကိုအသုံးပြုပြီး၊ runtime တွင် mode သို့ပြောင်းလဲသောအခါလက်ရှိ pacing rate ကိုဆက်အသုံးပြုသည်။

### Configuration

| Field                | Default      | အဓိပ္ပာယ်                                 |
| -------------------- | ----------- | ----------------------------- |
| `initial_cwnd`       | 12 000 bytes | Initial window                            |
| `min_cwnd`           | 2 400 bytes  | Window lower bound                        |
| `max_cwnd`           | 64 MiB       | Window upper bound                        |
| `pacing_gain_ppm`    | 1 000 000    | Pacing gain၊ parts per million ယူနစ်ဖြင့် |
| `burst_byte_max`     | 64 KiB       | Single-burst upper limit                  |
| `target_queue_delay` | 10 ms        | `Smooth` ၏ target queue delay             |

`Fixed` mode တွင် `pacing_gain_ppm` သည် fixed pacing rate ကိုဖော်ပြပြီး၊ unit သည် bytes per second ဖြစ်ကာ gain မဟုတ်ပါ။ `sanitized()` သည် window နှင့် target delay များကို reasonableness range အတွင်း clip လုပ်သည်။

### Encoding/Decoding နှင့် Numerical Utilities

`CongestionConfig`၊ `CongestionMode`၊ `CongestionState` နှင့် `CongestionSnapshot` တို့သည် [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) ၏ `Encode` နှင့် `Decode` ကို implement လုပ်ထားသည်။ `Duration` ကို microseconds `u64` အဖြစ် encode လုပ်ပြီး၊ mode နှင့် state ကို `u8` အဖြစ် encode လုပ်သည်။ undefined enum value များအတွက် error ပြန်သက်ရောက်သည်။ `SendDecision` နှင့် `HighspeedTuning` သည် local use သာဖြစ်ပြီး wire format တွင်မပါဝင်ပါ။

`num` မော်ဂျူးသည် `mul_div`၊ `mul_div_ppm`၊ `mul_div_ns`၊ `byte_per_sec` တို့ကို ပံ့ပိုးပေးပြီး 64-bit fixed-point တွက်ချက်မှုဖြင့် software 128-bit division ကို ရှောင်ရှားသည်။ `time` မော်ဂျူးသည် `micro` ကို ပံ့ပိုးပေးသည်။ `MinMax` သည် O(1) ရွေ့လျားဝင်းဒိုး အစွန်းတန်ဖိုး စစ်ထုတ်ကိရိယာ ဖြစ်သည်။ ပို့ဆောင်မှု bandwidth ကို ကိုယ်တိုင် ခန့်မှန်းလိုပါက `DeliveryRateEstimator` နှင့် `RateSample`၊ `PktRateState` တို့ကို တိုက်ရိုက် အသုံးပြုနိုင်သည်။

## Performance Benchmark Details

${ ./bench/detail.md }
