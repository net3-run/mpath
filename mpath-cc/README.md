[![crates.io](https://img.shields.io/crates/v/net3-cc.svg)](https://crates.io/crates/net3-cc) [![docs.rs](https://img.shields.io/docsrs/net3-cc)](https://docs.rs/net3-cc) [![license](https://img.shields.io/badge/license-MulanPSL--2.0-blue.svg)](https://license.coscl.org.cn/MulanPSL2)

# Multi-path congestion control

`net3-cc` owns one congestion controller per logical path. The transport feeds it acknowledgements, losses and timeouts; the scheduler consumes only its send decisions.

The controller never touches a socket, starts no timer and allocates no memory. Time always comes from the caller as an `Instant`. Each path of a connection holds an independent instance, so congestion on one path never changes the window of another.

The four algorithms dispatch through `match`. A mode can be switched in place while running: window, RTT and pacing state carry over, with no reconnect and no loss of in-flight data.

## Usage

```rust
use std::time::{Duration, Instant};

use net3_cc::{AckSample, Congestion, CongestionConfig, CongestionMode, LossSample};

fn main() {
  let cfg = CongestionConfig::default();
  let now = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, now);

  // The transport reports one acknowledgement for this path.
  cc.on_ack(AckSample {
    now,
    pkt_num: 1,
    acked_byte: 1_200,
    rtt: Duration::from_millis(20),
    ack_delay: Duration::ZERO,
    delivered: 1_200,
    delivered_time: now,
  });

  // The scheduler asks whether it may send and how much to batch.
  let decision = cc.decision(now + Duration::from_millis(20));
  if decision.can_send {
    cc.on_sent(u64::from(decision.burst_byte_max));
  }

  // Switching replaces the controller in place and keeps window, RTT,
  // flight and pacing state.
  let balanced = cc.switch_mode(CongestionMode::Balanced, now + Duration::from_millis(40));
  assert_eq!(balanced.to, CongestionMode::Balanced);

  // A loss event halves the balanced window.
  cc.on_loss(LossSample {
    now: now + Duration::from_millis(60),
    pkt_num: 2,
    lost_byte: 1_200,
    persistent: false,
  });

  // The last switch reuses the reduced window instead of resetting it.
  let smooth = cc.switch_mode(CongestionMode::Smooth, now + Duration::from_millis(80));
  assert_eq!(smooth.to, CongestionMode::Smooth);
  assert_eq!(cc.snapshot().cwnd, smooth.cwnd);
}
```

## Interface

### `new(mode, cfg, now)`

Creates a controller with the given mode. `with_default` starts in the default high-speed mode.

### `on_ack(sample)`

Submits one acknowledgement. The controller updates the smoothed RTT, the RTT minimum, in-flight bytes and the bandwidth estimate, then adjusts the window and pacing rate.

### `on_loss(sample)`

Submits one loss. `persistent` marks a loss that survived one recovery round and is handled more aggressively. Repeated losses inside the recovery cooldown do not shrink the window twice.

### `on_timeout(now)` / `on_rto(now)`

Timeout or retransmission timeout: clear in-flight bytes, floor the window and resume probing.

### `pto()`

Returns the retransmission timeout estimate from the smoothed RTT and its variance; one second before any sample arrives.

### `on_sent(byte)` / `on_sent_at(byte, now)`

Records bytes handed to the NIC. The variant with `now` also records the send time used to compute `pacing_delay`.

### `decision(now)`

Returns one send decision:

- `can_send`: whether in-flight bytes are below the window.
- `pacing_delay`: how long until the next pacing window opens.
- `cwnd`, `inflight`: current window and in-flight bytes.
- `burst_byte_max`: batch limit for one wakeup, `min(config cap, cwnd)`; `Smooth` tightens it further to 8 KiB. The caller still takes the minimum with the path MTU and queue space.

### `switch_mode(mode, now)`

Replaces the controller in place and returns a `SwitchEvent` with the old mode, the new mode and the inherited window, threshold, RTT, in-flight bytes and pacing rate. Switching never resets flow state.

### `snapshot()`

Returns the observable state, field for field compatible with `net3 congestion get`. `queue_delay` already excludes `ack_delay` and means the same in all four modes.

## Modes

| Mode        | Approach                                                                              | Use                                   |
| ----------- | ------------------------------------------------------------------------------------- | ------------------------------------- |
| `Highspeed` | Estimate bandwidth and minimum RTT, rotate through ProbeBw gains, probe with ProbeRtt | Large files, backup                   |
| `Smooth`    | Drive queueing delay toward a target and refresh the base RTT periodically            | Background updates, video, games      |
| `Balanced`  | Slow start, cubic growth, multiplicative decrease with recovery cooldown              | Default general purpose               |
| `Fixed`     | Fixed window and fixed pacing rate                                                    | Restricted links, deterministic tests |

`Smooth` computes queueing delay as `rtt - min_rtt - ack_delay`. The base RTT is refreshed when a 60 second window expires, so a raised real baseline replaces the stale value; a path queued for the whole window shrinks briefly to probe the baseline again. Its batch limit is tightened to 8 KiB so one wakeup cannot build a queue.

`Fixed` ignores acknowledgements and losses for the window and only updates statistics, which keeps replays reproducible. A fresh instance uses the configured fixed rate; switching into `Fixed` at runtime keeps the inherited pacing rate.

## Configuration

| Field                | Default      | Meaning                            |
| -------------------- | ------------ | ---------------------------------- |
| `initial_cwnd`       | 12 000 bytes | Initial window                     |
| `min_cwnd`           | 2 400 bytes  | Window floor                       |
| `max_cwnd`           | 64 MiB       | Window ceiling                     |
| `pacing_gain_ppm`    | 1 000 000    | Pacing gain in parts per million   |
| `burst_byte_max`     | 32 KiB       | Batch limit for one wakeup         |
| `target_queue_delay` | 10 ms        | Target queueing delay for `Smooth` |

In `Fixed` mode `pacing_gain_ppm` carries the fixed pacing rate in bytes per second instead of a gain.

Per-group overrides and runtime configuration delivery belong to the layer above; the controller accepts the final `CongestionConfig`.

## Codec

Every type implements `Encode` and `Decode` from `net3_codec`. `Duration` is encoded as a microsecond `u64`; modes and states are encoded as `u8`. An undefined enum value on the wire is an error, never a silent default.
