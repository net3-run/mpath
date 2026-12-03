# Multipath Congestion Control

Provides allocation-free, I/O-free, trait-object-free congestion control per logical path: accepts ack, loss, and timeout samples; outputs window, pacing, and send decisions. Time is passed by the caller as an `Instant`; the controller never spawns timers.

Multiple paths within the same connection each hold an independent instance. The four algorithms are statically dispatched via `match` and can be swapped in place at runtime, inheriting window, RTT, in-flight bytes, and pacing state.

## Performance Comparison

${ ./bench/overview.md }

## Usage and Interface

```rust
//! Demonstrates submitting ack and loss samples, consuming send decisions, and switching congestion control modes in place.

use std::time::{Duration, Instant};

use mpath_cc::{AckSample, Congestion, CongestionConfig, CongestionMode, LossSample};

fn main() {
  let cfg = CongestionConfig::default();
  let now = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, now);

  // The transport layer reports a path ack sample
  cc.on_ack(AckSample {
    now,
    pkt_num: 1,
    acked_byte: 1_200,
    rtt: Duration::from_millis(20),
    ack_delay: Duration::ZERO,
    delivered: 1_200,
    delivered_time: now,
  });

  // The scheduler queries whether sending is allowed and the per-batch burst cap
  let decision = cc.decision(now + Duration::from_millis(20));
  if decision.can_send {
    cc.on_sent(u64::from(decision.burst_byte_max));
  }

  // Switch modes in place at runtime, preserving window, RTT, in-flight bytes, and pacing state
  let balanced = cc.switch_mode(CongestionMode::Balanced, now + Duration::from_millis(40));
  assert_eq!(balanced.to, CongestionMode::Balanced);

  // A loss event causes the Balanced window to back off
  cc.on_loss(LossSample {
    now: now + Duration::from_millis(60),
    pkt_num: 2,
    lost_byte: 1_200,
    persistent: false,
  });

  // A subsequent switch inherits the reduced window instead of restarting slow start
  let smooth = cc.switch_mode(CongestionMode::Smooth, now + Duration::from_millis(80));
  assert_eq!(smooth.to, CongestionMode::Smooth);
  assert_eq!(cc.snapshot().cwnd, smooth.cwnd);
}
```

### Construction and Mode Switching

`Congestion::new(mode, cfg, now)` creates a controller in the specified mode; `with_default(cfg, now)` uses `Highspeed`; `new_with_tuning` additionally specifies high-speed engine parameters; `from_core` restores from an existing `CoreState`.

`switch_mode(mode, now)` replaces the algorithm in place and returns a `SwitchEvent` containing the old mode, new mode, and inherited `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, and `pacing_rate`.

`mode`, `cfg`, `tuning` / `set_tuning`, and `core_ref` / `into_core` are used to query or migrate internal state.

### Event Input

`AckSample` fields include `now`, `pkt_num`, `acked_byte`, `rtt`, `ack_delay`, `delivered`, and `delivered_time`; `ack_delay` is subtracted from queueing delay. `on_ack` submits a single ack; `on_ack_with` / `on_ack_rate` may carry additional rate samples.

`LossSample`'s `persistent` flag indicates a recovery round has not yet repaired the loss. `on_loss` submits a loss event; `on_loss_detail(sample, repeat_loss)` marks a retransmitted packet lost again via `repeat_loss` (LADR); repeated losses during the recovery cooldown do not reduce the window further.

`on_timeout(now)` clears in-flight bytes, drops the window to its floor, and re-probes. `on_ecn_ce(now)` / `on_ecn_ce_cnt(now, cnt)` handle ECN congestion marks; `refund_spurious_loss(byte)` refunds a falsely detected loss.

### Send Registration and Query

`on_sent(byte)` registers bytes handed to the NIC; `on_sent_at(byte, now)` additionally records the send timestamp for pacing computation; `on_overhead_at` registers the sent volume including header overhead.

`decision(now)` returns a `SendDecision`:

- `can_send`: whether in-flight bytes are below the window.
- `pacing_delay`: how long to wait until the next pacing time slot opens.
- `cwnd`, `inflight`: current window and in-flight bytes.
- `burst_byte_max`: per-burst cap, computed as `min(configured cap, cwnd)`; `Smooth` further tightens it to 8 KiB. The caller must still take the minimum with path MTU and send-queue headroom.

`pto()` returns the retransmission-timeout estimate (one second when no samples are available); `pacing_wait_for(byte, now)` returns the wait time to send the specified number of bytes.

`snapshot()` returns a `CongestionSnapshot` containing `mode`, `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `queue_delay`, `loss_ppm`, and `state`. Shortcut accessors are provided for `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `state`, and `loss_ppm`.

### Modes

| Mode        | Strategy                                                                                               | Use case                                 |
| ----------- | ------------------------------------------------------------- | -------------------- |
| `Highspeed` | Estimates bandwidth and minimum RTT; rotates via ProbeBw and performs ProbeRtt window-reduction probes | Large files, backup                      |
| `Smooth`    | Drives queueing delay toward a target; periodically refreshes baseline RTT                             | Background updates, video, gaming        |
| `Balanced`  | Slow start, cubic growth, RFC 9438 loss back-off (beta = 0.7), and recovery cooldown                   | Default general-purpose                  |
| `Fixed`     | Fixed window and fixed pacing rate                                                                     | Constrained links, deterministic testing |

`Highspeed` adjusts pacing using delivered bandwidth, queueing-delay gradient, and loss slope. When queueing delay is below 10 ms and not rising, the event is treated as random loss: the window stays put, pacing is compensated to `bandwidth / (1 − loss rate)` with a +25 % cap, and true losses are recovered via selective retransmission. After detecting ISP token-bucket shaping, the measured rate is locked in; when the cap is lifted, a `2x → 4x → 8x` stepwise probe is performed.

For `Smooth`, queueing delay is `rtt - min_rtt - ack_delay`; when it has not exceeded the target and loss has not worsened, the halving step is skipped; the baseline RTT is refreshed after a 60-second window. The per-burst cap is fixed at 8 KiB.

`Fixed` ignores ack and loss effects on the window and only updates statistics; a newly created instance uses the configured fixed rate, while switching into it at runtime retains the current pacing rate.

### Configuration

| Field                | Default      | Meaning                            |
| -------------------- | ----------- | ----------------------------- |
| `initial_cwnd`       | 12 000 bytes | Initial window                     |
| `min_cwnd`           | 2 400 bytes  | Window floor                       |
| `max_cwnd`           | 64 MiB       | Window cap                         |
| `pacing_gain_ppm`    | 1 000 000    | Pacing gain, in one-millionths     |
| `burst_byte_max`     | 64 KiB       | Per-burst cap                      |
| `target_queue_delay` | 10 ms        | Target queueing delay for `Smooth` |

In `Fixed` mode, `pacing_gain_ppm` represents a fixed pacing rate in bytes per second rather than a gain. `sanitized()` clamps window values and target delay to sensible ranges.

### Serialization and Numeric Utilities

`CongestionConfig`, `CongestionMode`, `CongestionState`, and `CongestionSnapshot` implement `Encode` and `Decode` from [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec). `Duration` is encoded as a microsecond `u64`; mode and state are encoded as `u8`; undefined enum variants return an error. `SendDecision` and `HighspeedTuning` are local-only and do not appear on the wire.

The `num` module provides `mul_div`, `mul_div_ppm`, `mul_div_ns`, and `byte_per_sec`, using 64-bit fixed-point arithmetic to avoid software 128-bit division; the `time` module provides `micro`; `MinMax` is an O(1) sliding-window extremum filter. When you need to estimate delivery bandwidth yourself, you can directly use `DeliveryRateEstimator` together with `RateSample` and `PktRateState`.

## Performance Evaluation Details

${ ./bench/detail.md }
