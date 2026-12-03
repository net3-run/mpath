# ਮਲਟੀ-ਪਾਥ ਕਨਜ਼ੈਸ਼ਨ ਕੰਟਰੋਲ

ਹਰ ਲੌਜਿਕਲ ਪਾਥ ਲਈ I/O-ਮੁਕਤ, ਅਲੋਕੇਸ਼ਨ-ਮੁਕਤ, trait ਆਬਜੈਕਟ-ਮੁਕਤ ਕਨਜ਼ੈਸ਼ਨ ਕੰਟਰੋਲ: ਇਨਪੁਟ 'ਚ ਅਕਨਾ, ਪਾਕਟ ਲਾਸ ਤੇ ਟਾਈਮਆਊਟ ਸੰਪਲ; ਆਉਟਪੁਟ 'ਚ ਵਿੰਡੋ, ਪੇਸਿੰਗ ਤੇ ਭੇਜਣ ਦਾ ਫੈਸਲਾ। ਸਮਾਂ ਕਾਲਰ ਵੱਲੋਂ `Instant` ਵਜੋਂ ਦਿੱਤਾ ਜਾਂਦਾ ਹੈ; ਕੰਟਰੋਲਰ ਕੋਈ ਟਾਈਮਰ ਚਾਲੂ ਨਹੀਂ ਕਰਦਾ।

ਇੱਕੋ ਕਨੈਕਸ਼ਨ ਦੀਆਂ ਕਈ ਪਾਥਾਂ ਕੋਲ ਅਡੋਲ ਇੰਸਟਾਂਸ ਹੁੰਦੇ ਹਨ। ਚਾਰ ਅਲਗੋਰਿਦਮ `match` ਨਾਲ ਸਟੈਟਿਕ ਡਿਸਪੈਚ ਕੀਤੇ ਜਾਂਦੇ ਹਨ; ਚਾਲੂ ਹੋਣ ਦੌਰਾਨ ਜਗ੍ਹਾ 'ਤੇ ਸਵੈਚ ਕੀਤਾ ਜਾ ਸਕਦਾ ਹੈ ਤੇ ਵਿੰਡੋ, RTT, ਇਨਫਲਾਇਟ ਬਾਈਟ ਤੇ ਪੇਸਿੰਗ ਸਟੇਟ ਦਾ ਵਾਰਸ਼ਾ ਲਿਆ ਜਾਂਦਾ ਹੈ।

## ਪ੍ਰਫਾਰਮੰਸ ਤੁਲਨਾ

${ ./bench/overview.md }

## ਵਰਤੋਂ ਤੇ ਇੰਟਰਫੇਸ

```rust
//! ਅਕਨਾ ਤੇ ਪਾਕਟ ਲਾਸ ਸੰਪਲ ਜਮ੍ਹਾਂ ਕਰਨਾ, ਭੇਜਣ ਦੇ ਫੈਸਲੇ ਦੀ ਵਰਤੋਂ ਕਰਨਾ ਤੇ ਜਗ੍ਹਾ 'ਤੇ ਕਨਜ਼ੈਸ਼ਨ ਕੰਟਰੋਲ ਮੋਡ ਸਵੈਚ ਕਰਨਾ ਦਿਖਾਉਂਦਾ ਹੈ।

use std::time::{Duration, Instant};

use mpath_cc::{AckSample, Congestion, CongestionConfig, CongestionMode, LossSample};

fn main() {
  let cfg = CongestionConfig::default();
  let now = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, now);

  // ਟ੍ਰਾਂਸਪੋਰਟ ਲੇਵਲ ਇੱਕ ਪਾਥ ਅਕਨੋ ਸੰਪਲ ਰਿਪੋਰਟ ਕਰਦਾ ਹੈ
  cc.on_ack(AckSample {
    now,
    pkt_num: 1,
    acked_byte: 1_200,
    rtt: Duration::from_millis(20),
    ack_delay: Duration::ZERO,
    delivered: 1_200,
    delivered_time: now,
  });

  // ਸਕੇਡੁਲਰ ਆਖਦਾ ਹੈ ਕਿ ਹੁਣ ਭੇਜਣ ਯੋਗ ਹੈ ਜਾਂ ਨਹੀਂ ਤੇ ਇੱਕ ਬੈਚ ਬਰਸਟ ਦੀ ਸਿਮਾ ਕੀ ਹੈ
  let decision = cc.decision(now + Duration::from_millis(20));
  if decision.can_send {
    cc.on_sent(u64::from(decision.burst_byte_max));
  }

  // ਚਾਲੂ ਹੋਣ ਦੌਰਾਨ ਜਗ੍ਹਾ 'ਤੇ ਮੋਡ ਸਵੈਚ ਕਰੋ, ਵਿੰਡੋ, RTT, ਇਨਫਲਾਇਟ ਬਾਈਟ ਤੇ ਪੇਸਿੰਗ ਸਟੇਟ ਸੰਭਾਲ ਕੇ
  let balanced = cc.switch_mode(CongestionMode::Balanced, now + Duration::from_millis(40));
  assert_eq!(balanced.to, CongestionMode::Balanced);

  // ਪਾਕਟ ਲਾਸ ਈਵੈਂਟ ਤੋਂ Balanced ਵਿੰਡੋ ਘਟਦੀ ਹੈ
  cc.on_loss(LossSample {
    now: now + Duration::from_millis(60),
    pkt_num: 2,
    lost_byte: 1_200,
    persistent: false,
  });

  // ਦੁਬਾਰਾ ਸਵੈਚ ਕਰਨੇ 'ਤੇ ਘਟਾਈ ਹੋਈ ਵਿੰਡੋ ਦਾ ਵਾਰਸ਼ਾ ਲਿਆ ਜਾਂਦਾ ਹੈ, ਨਵਾਂ ਸਲੋ-ਸਟਾਰਟ ਨਹੀਂ
  let smooth = cc.switch_mode(CongestionMode::Smooth, now + Duration::from_millis(80));
  assert_eq!(smooth.to, CongestionMode::Smooth);
  assert_eq!(cc.snapshot().cwnd, smooth.cwnd);
}
```

### ਬਣਾਈ ਤੇ ਸਵੈਚਿੰਗ

`Congestion::new(mode, cfg, now)` ਨਿਰਧਿਸ਼ਤ ਮੋਡ ਦਾ ਕੰਟਰੋਲਰ ਬਣਾਉਂਦਾ ਹੈ, `with_default(cfg, now)` `Highspeed` ਵਰਤਦਾ ਹੈ, `new_with_tuning` ਨਾਲ ਹਾਈ-ਸਪੀਡ ਇੰਜਣ ਪੈਰਾਮੀਟਰ ਵੀ ਨਿਰਧਾਰਤ ਕੀਤੇ ਜਾਂਦੇ ਹਨ, `from_core` ਮੌਜੂਦਾ `CoreState` ਤੋਂ ਰਿਕਾਵਰ ਕਰਦਾ ਹੈ।

`switch_mode(mode, now)` ਜਗ੍ਹਾ 'ਤੇ ਅਲਗੋਰਿਦਮ ਬਦਲਦਾ ਹੈ ਤੇ `SwitchEvent` ਵਾਪਸ ਕਰਦਾ ਹੈ, ਜਿਸ 'ਚ ਪੁਰਾਣਾ ਮੋਡ, ਨਵਾਂ ਮੋਡ ਤੇ ਵਾਰਸ਼ਾ ਕੀਤੇ `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate` ਸ਼ਾਮਲ ਹਨ।

`mode`, `cfg`, `tuning` / `set_tuning`, `core_ref` / `into_core` ਆੰਦਰੂਨੀ ਸਟੇਟ ਦਾ ਜਾਇਜ਼ਾ ਲੈਣ ਜਾਂ ਟ੍ਰਾਂਸਫ਼ਰ ਕਰਨ ਲਈ ਵਰਤੇ ਜਾਂਦੇ ਹਨ।

### ਈਵੈਂਟ ਇਨਪੁਟ

`AckSample` ਦੇ ਫੀਲਡ `now`, `pkt_num`, `acked_byte`, `rtt`, `ack_delay`, `delivered` ਤੇ `delivered_time` ਹਨ; `ack_delay` ਨੂੰ ਕੀ ਡਿਲੇਅ ਤੋਂ ਘਟਾਇਆ ਜਾਂਦਾ ਹੈ। `on_ack` ਇੱਕ ਅਕਨੋ ਜਮ੍ਹਾਂ ਕਰਦਾ ਹੈ, `on_ack_with` / `on_ack_rate` ਨਾਲ ਹੋਰ ਰੇਟ ਸੰਪਲ ਜੋੜੇ ਜਾ ਸਕਦੇ ਹਨ।

`LossSample` ਦਾ `persistent` ਦਰਸਾਉਂਦਾ ਹੈ ਕਿ ਇੱਕ ਰਿਕਾਵਰੀ ਰਾਊਂਡ ਅਜੇ ਤੱਕ ਫਿਕਸ ਨਹੀਂ ਹੋਇਆ। `on_loss` ਪਾਕਟ ਲਾਸ ਜਮ੍ਹਾਂ ਕਰਦਾ ਹੈ, `on_loss_detail(sample, repeat_loss)` `repeat_loss` ਨਾਲ ਰੀਟ੍ਰਾਂਸਮਿਟ ਪਾਕਟ ਦੁਬਾਰਾ ਖੁਆ ਜਾਣ (LADR) ਨੂੰ ਚਿੰਨ੍ਹਿਤ ਕਰਦਾ ਹੈ; ਰਿਕਾਵਰੀ ਕੂਲਡਾਊਨ ਦੀ ਅਵਧੀ 'ਚ ਦੁਬਾਰਾ ਲਾਸ ਵਿੰਡੋ ਨਹੀਂ ਘਟਾਉਂਦਾ।

`on_timeout(now)` ਇਨਫਲਾਇਟ ਬਾਈਟ ਖਾਲੀ ਕਰਦੀ ਹੈ, ਵਿੰਡੋ ਘੱਟੋ-ਘੱਟ 'ਤੇ ਆਉਂਦੀ ਹੈ ਤੇ ਦੁਬਾਰਾ ਪ੍ਰੋਬ ਕੀਤਾ ਜਾਂਦਾ ਹੈ। `on_ecn_ce(now)` / `on_ecn_ce_cnt(now, cnt)` ECN ਕਨਜ਼ੈਸ਼ਨ ਮਾਰਕ ਹਾਂਡਲ ਕਰਦੇ ਹਨ, `refund_spurious_loss(byte)` ਗਲਤ ਲਾਸ ਮੁੜ ਵਾਪਸ ਕਰਦਾ ਹੈ।

### ਭੇਜਣ ਰਜਿਸਟਰੇਸ਼ਨ ਤੇ ਖੋਜ

`on_sent(byte)` NIC ਕੋਲ ਭੇਜੇ ਬਾਈਟਾਂ ਦਾ ਰਜਿਸਟਰੇਸ਼ਨ ਕਰਦਾ ਹੈ; `on_sent_at(byte, now)` ਭੇਜਣ ਦੇ ਸਮੇਂ ਨੂੰ ਵੀ ਦਰਜ ਕਰਦਾ ਹੈ, ਪੇਸਿੰਗ ਗਣਨਾ ਲਈ; `on_overhead_at` ਹੈਡਰ ਓਵਰਹੈਡ ਸਹਿਤ ਭੇਜਣ ਮਾਤਰਾ ਰਜਿਸਟਰ ਕਰਦਾ ਹੈ।

`decision(now)` `SendDecision` ਵਾਪਸ ਕਰਦਾ ਹੈ:

- `can_send`: ਕੀ ਇਨਫਲਾਇਟ ਬਾਈਟ ਵਿੰਡੋ ਤੋਂ ਘੱਟ ਹਨ।
- `pacing_delay`: ਅਗਲੇ ਪੇਸਿੰਗ ਟਾਈਮ-ਵਿੰਡੋ ਖੁੱਲ੍ਹਣ ਤੱਕ ਕਿੰਨਾ ਸਮਾਂ ਚਾਹੀਦਾ ਹੈ।
- `cwnd`, `inflight`: ਮੌਜੂਦਾ ਵਿੰਡੋ ਤੇ ਇਨਫਲਾਇਟ ਬਾਈਟ।
- `burst_byte_max`: ਇੱਕ ਬਰਸਟ ਦੀ ਸਿਮਾ, `min(ਕਨਫਿਗਿਊਰੇਸ਼ਨ ਮੈਕਸ, cwnd)` ਲਈ; `Smooth` ਇਹਨੂੰ 8 KiB ਤੱਕ ਹੋਰ ਸੁੰਗੇ ਕਰਦਾ ਹੈ। ਕਾਲਰ ਨੂੰ ਅਜੇ ਵੀ ਪਾਥ MTU ਤੇ ਟ੍ਰਾਂਸਮਿਸ਼ਨ ਕੀ ਯੂਟੀ ਦੇ ਨਾਲ ਮਿੰਨ ਲੈਣਾ ਪਵੇਗਾ।

`pto()` ਰੀਟ੍ਰਾਂਸਮਿਸ਼ਨ ਟਾਈਮਆਊਟ ਅੰਦਾਜ਼ਾ ਵਾਪਸ ਕਰਦਾ ਹੈ, ਕੋਈ ਸੰਪਲ ਨਾ ਹੋਵੇ ਤਾਂ ਇੱਕ ਸਕਿੰਟ; `pacing_wait_for(byte, now)` ਨਿਰਧਾਰਤ ਬਾਈਟ ਭੇਜਣ ਲਈ ਕਿੰਨਾ ਸਮਾਂ ਚਾਹੀਦਾ ਹੈ।

`snapshot()` `CongestionSnapshot` ਵਾਪਸ ਕਰਦਾ ਹੈ, ਜਿਸ 'ਚ `mode`, `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `queue_delay`, `loss_ppm` ਤੇ `state` ਹਨ। `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `state`, `loss_ppm` ਲਈ ਕੁਇਿਕ ਆਕਸੈਸ ਉਪਲਬਧ ਹੈ।

### ਮੋਡ

| ਮੋਡ         | ਵਿਚਾਰ                                                                               | ਵਰਤੋਂ                         |
| ----------- | ------------------------------------------------------------- | -------------------- |
| `Highspeed` | ਬੈਂਡਵਿਡਥ ਤੇ ਮਿਨਿਮਮ RTT ਦਾ ਅੰਦਾਜ਼ਾ, ProbeBw ਨਾਲ ਰੋਟੇਸ਼ਨ ਤੇ ProbeRtt ਵਿੰਡੋ-ਆਧਾਨ ਪ੍ਰੋਬ | ਵੱਡੇ ਫਾਈਲ, ਬੈਕਅੱਪ             |
| `Smooth`    | ਕੀ ਡਿਲੇਅ ਨੂੰ ਟਾਰਗੇਟ 'ਤੇ ਲਿਏ ਜਾਣਾ, ਪੈਰੀਓਡਿਕ ਤੌਰ 'ਤੇ ਬੇਸਲਾਈਨ RTT ਰਿਫਰੈਸ਼              | ਬੈਕਗਰਾਊਂਡ ਅੱਪਡੇਟ, ਵੀਡੀਓ, ਗੇਮ  |
| `Balanced`  | ਸਲੋ-ਸਟਾਰਟ, ਕਿਊਬਿਕ ਗ੍ਰੋਥ, RFC 9438 ਪਾਕਟ-ਲਾਸ ਬੈਕਓਫ਼ (beta = 0.7) ਤੇ ਰਿਕਾਵਰੀ ਕੂਲਡਾਊਨ   | ਡਿਫ਼ੌਲਟ ਜਨਰਲ                  |
| `Fixed`     | ਨਿਰਧਾਰਤ ਵਿੰਡੋ ਤੇ ਨਿਰਧਾਰਤ ਪੇਸਿੰਗ ਰੇਟ                                                 | ਸੀਮਿਤ ਲਿੰਕ, ਡਿਟਰਮਿਨਿਸਟਿਕ ਟੈਸਟ |

`Highspeed` ਡਿਲੀਵਰਡ ਬੈਂਡਵਿਡਥ, ਕੀ ਡਿਲੇਅ ਗ੍ਰੇਡੀਐਂਟ ਤੇ ਪਾਕਟ-ਲਾਸ ਸਲੋਪ ਜੋੜਕੇ ਪੇਸਿੰਗ ਐਡਜਸਟ ਕਰਦਾ ਹੈ। ਕੀ ਡਿਲੇਅ 10 ms ਤੋਂ ਘੱਟ ਹੋਵੇ ਤੇ ਵਧਦਾ ਨਾ ਹੋਵੇ ਤਾਂ ਰੈਂਡਮ ਲਾਸ ਵਜੋਂ ਹਾਂਡਲ ਕੀਤਾ ਜਾਂਦਾ ਹੈ: ਵਿੰਡੋ ਚੱਲਦੀ ਨਹੀਂ, ਪੇਸਿੰਗ `ਬੈਂਡਵਿਡਥ / (1 - ਲਾਸ-ਰੇਟ)` ਤੱਕ ਕੰਪੇਂਸੇਟ ਕੀਤਾ ਜਾਂਦਾ ਹੈ, ਸਿਮਾ +25%, ਅਸਲ ਲਾਸ ਸਿਲੈਕਟਿਵ ਰੀਟ੍ਰਾਂਸਮਿਸ਼ਨ ਨਾਲ ਭਰਿਆ ਜਾਂਦਾ ਹੈ। ISP ਟੋਕਨ-ਬੱਕਟ ਕੱਟ ਦੇਖੀ ਜਾਣ 'ਤੇ ਮਾਪੀ ਹੋਈ ਰੇਟ ਲਾਕ ਕੀਤੀ ਜਾਂਦੀ ਹੈ, ਰੇਟ-ਲਿਮਿਟਿੰਗ ਖਤਮ ਹੋਣ 'ਤੇ `2x → 4x → 8x` ਸਟੈਪਰਡ ਪ੍ਰੋਬ ਕੀਤਾ ਜਾਂਦਾ ਹੈ।

`Smooth` ਦਾ ਕੀ ਡਿਲੇਅ `rtt - min_rtt - ack_delay` ਹੈ, ਲਿਮਿਟ ਟੱਪਣ ਜਾਂ ਲਾਸ ਵਿਗੜਨ ਨਾ ਹੋਵੇ ਤਾਂ ਹਾਫ਼-ਕੱਟ ਛੱਡਿਆ ਜਾਂਦਾ ਹੈ; ਬੇਸਲਾਈਨ RTT 60 ਸਕਿੰਟ ਵਿੰਡੋ ਬਾਅਦ ਰਿਫਰੈਸ਼ ਹੁੰਦਾ ਹੈ। ਇੱਕ-ਬਾਰ ਬਰਸਟ ਸਿਮਾ 8 KiB 'ਤੇ ਸਥਿਰ ਹੈ।

`Fixed` ਅਕਨਾ ਤੇ ਲਾਸ ਦੇ ਵਿੰਡੋ 'ਤੇ ਪ੍ਰਭਾਵ ਨੂੰ ਭੁਲਦਾ ਹੈ, ਸਿਰਫ਼ ਸਟੈਟਿਸਟਿਕਸ ਅੱਪਡੇਟ ਕਰਦਾ ਹੈ; ਨਵਾਂ ਇੰਸਟਾਂਸ ਕਨਫਿਗਿਊਰੇਸ਼ਨ 'ਚ ਨਿਰਧਾਰਤ ਰੇਟ ਵਰਤਦਾ ਹੈ, ਚਾਲੂ ਹੋਣ ਦੌਰਾਨ ਸਵੈਚ ਕਰਨ 'ਤੇ ਮੌਜੂਦਾ ਪੇਸਿੰਗ ਰੇਟ ਨੂੰ ਜੋੜਦਾ ਰਹਿੰਦਾ ਹੈ।

### ਕਨਫਿਗਿਊਰੇਸ਼ਨ

| ਫੀਲਡ                 | ਡਿਫ਼ੌਲਟ ਮੁੱਲ | ਅਰਥ                                  |
| -------------------- | ----------- | ----------------------------- |
| `initial_cwnd`       | 12 000 ਬਾਈਟ  | ਸ਼ੁਰੂਆਤੀ ਵਿੰਡੋ                       |
| `min_cwnd`           | 2 400 ਬਾਈਟ   | ਵਿੰਡੋ ਘੱਟੋ-ਘੱਟ                       |
| `max_cwnd`           | 64 MiB       | ਵਿੰਡੋ ਵੱਧੋ-ਵੱਧ                       |
| `pacing_gain_ppm`    | 1 000 000    | ਪੇਸਿੰਗ ਗੇਨ, ਮਿਲੀਅਨ-ਵਾ-ਏਕਕ ਪੈਮਾਨੇ 'ਤੇ |
| `burst_byte_max`     | 64 KiB       | ਇੱਕ-ਬਾਰ ਬਰਸਟ ਸਿਮਾ                    |
| `target_queue_delay` | 10 ms        | `Smooth` ਦਾ ਟਾਰਗੇਟ ਕੀ ਡਿਲੇਅ          |

`Fixed` ਮੋਡ 'ਚ `pacing_gain_ppm` ਨਿਰਧਾਰਤ ਪੇਸਿੰਗ ਰੇਟ ਦਰਸਾਉਂਦਾ ਹੈ, ਇਕਾਈ ਬਾਈਟ-ਪਰ-ਸਕਿੰਟ ਹੈ, ਗੇਨ ਨਹੀਂ। `sanitized()` ਵਿੰਡੋ ਤੇ ਟਾਰਗੇਟ ਡਿਲੇਅ ਨੂੰ ਢੁਕਵੇਂ ਰੇਂਜ 'ਚ ਕੱਲ ਕਰਦਾ ਹੈ।

### ਐਨਕੋਡਿੰਗ-ਡੀਕੋਡਿੰਗ ਤੇ ਨੰਬਰਿਕ ਟੂਲ

`CongestionConfig`, `CongestionMode`, `CongestionState` ਤੇ `CongestionSnapshot` [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) ਦਾ `Encode` ਤੇ `Decode` ਲੰਘਾਉਂਦੇ ਹਨ। `Duration` ਮਾਈਕ੍ਰੋਸਕਿੰਟ `u64` ਵਜੋਂ ਐਨਕੋਡ ਹੁੰਦਾ ਹੈ, ਮੋਡ ਤੇ ਸਟੇਟ `u8` ਵਜੋਂ; ਅਨਿਧਾਰਿਤ ਐਨਮ ਐਨੂਮ ਵੈਲਿਊ ਗਲਤੀ ਵਾਪਸ ਕਰਦੀ ਹੈ। `SendDecision` ਤੇ `HighspeedTuning` ਸਿਰਫ਼ ਲੋਕਲ ਵਰਤੋਂ ਲਈ ਹਨ, ਵਾਇਰ-ਫਾਰਮੈਟ 'ਚ ਨਹੀਂ ਆਉਂਦੇ।

`num` ਮੋਡਿਊਲ `mul_div`, `mul_div_ppm`, `mul_div_ns`, ਅਤੇ `byte_per_sec` ਪ੍ਰਦਾਨ ਕਰਦਾ ਹੈ, ਜੋ 64-ਬਿੱਟ ਫਿਕਸਡ-ਪਾਇੰਟ ਗਣਨਾਵਾਂ ਨਾਲ ਸਾਫ਼ਟਵੇਅਰ-ਆਧਾਰਿਤ 128-ਬਿੱਟ ਵੰਡ ਤੋਂ ਬਚਾਉਂਦਾ ਹੈ; `time` ਮੋਡਿਊਲ `micro` ਪ੍ਰਦਾਨ ਕਰਦਾ ਹੈ; `MinMax` ਇੱਕ O(1) ਸਲਾਈਡਿੰਗ-ਵਿੰਡੋ ਐਕਸਟ੍ਰੀਮਮ ਫਿਲਟਰ ਹੈ। ਜੇ ਡੈਲੀਵਰੀ ਬੈਂਡਵਿੱਥ ਦਾ ਅੰਦਾਜ਼ਾ ਆਪਣੇ ਆਪ ਲਾਉਣਾ ਹੋਵੇ, ਤਾਂ ਸਿੱਧੇ `DeliveryRateEstimator` ਅਤੇ `RateSample`, `PktRateState` ਦੀ ਵਰਤੋਂ ਕੀਤੀ ਜਾ ਸਕਦੀ ਹੈ।

## ਪ੍ਰਫਾਰਮੰਸ ਮੁਲਾਂਕਣ ਵੇਰਵਾ

${ ./bench/detail.md }
