# Maraming-landas na Kontrol ng Konhestyon

Para sa bawat logical na landas, naglalaan ng walang I/O, walang allocation, walang trait object na kontrol ng konhestyon: pumasok ang mga ACK, packet loss, at timeout samples; lumabas ang window, pacing, at send decision. Ipinasa ng caller ang oras bilang `Instant`; hindi nagse-start ng timer ang controller.

Ang bawat landas ng isang koneksyon ay may sariling hiwalay na instance. Ang apat na algorithm ay ginagamitan ng `match` para sa static dispatch; maaaring i-switch in-place habang umiikot at pamanahin ang window, RTT, inflight bytes, at pacing state.

## Paghahambing ng Performance

${ ./bench/overview.md }

## Paggamit at Interface

```rust
//! Paghahabol ng pagpasumite ng ACK at packet loss sample, paggamit ng send decision, at in-place switching ng mode ng kontrol ng konhestyon.

use std::time::{Duration, Instant};

use mpath_cc::{AckSample, Congestion, CongestionConfig, CongestionMode, LossSample};

fn main() {
  let cfg = CongestionConfig::default();
  let now = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, now);

  // Inilalathala ng transport layer ang isang path ACK sample
  cc.on_ack(AckSample {
    now,
    pkt_num: 1,
    acked_byte: 1_200,
    rtt: Duration::from_millis(20),
    ack_delay: Duration::ZERO,
    delivered: 1_200,
    delivered_time: now,
  });

  // Tinatanong ng scheduler kung maaari pang mag-send ngayon at ang burst limit ng isang batch
  let decision = cc.decision(now + Duration::from_millis(20));
  if decision.can_send {
    cc.on_sent(u64::from(decision.burst_byte_max));
  }

  // In-place switch ng mode habang umiikot; pinapanatili ang window, RTT, inflight bytes, at pacing state
  let balanced = cc.switch_mode(CongestionMode::Balanced, now + Duration::from_millis(40));
  assert_eq!(balanced.to, CongestionMode::Balanced);

  // Ang packet loss event ang nagpapatuloy sa pagbaba ng window sa Balanced
  cc.on_loss(LossSample {
    now: now + Duration::from_millis(60),
    pkt_num: 2,
    lost_byte: 1_200,
    persistent: false,
  });

  // Kapag is-switch ulit, pamanahin ang nababawasan na window, hindi muling slow start
  let smooth = cc.switch_mode(CongestionMode::Smooth, now + Duration::from_millis(80));
  assert_eq!(smooth.to, CongestionMode::Smooth);
  assert_eq!(cc.snapshot().cwnd, smooth.cwnd);
}
```

### Paglikha at Pagpapalit

Ang `Congestion::new(mode, cfg, now)` ay naglilikha ng controller sa tiyak na mode; ang `with_default(cfg, now)` ay gumagamit ng `Highspeed`; ang `new_with_tuning` ay may karagdagang high-speed engine parameters; ang `from_core` ay humuhubog mula sa umiiral na `CoreState`.

Ang `switch_mode(mode, now)` ay nagpapalit ng algorithm in-place at nagbabalik ng `SwitchEvent`, na naglalaman ng lumang mode, bagong mode, at pamanang `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, at `pacing_rate`.

Ang `mode`, `cfg`, `tuning` / `set_tuning`, at `core_ref` / `into_core` ay ginagamit para sa pagtanong o paglipat ng internal state.

### Pagsusumite ng Event

Ang mga field ng `AckSample` ay kinakabibilangan ng `now`, `pkt_num`, `acked_byte`, `rtt`, `ack_delay`, `delivered`, at `delivered_time`; ang `ack_delay` ay binabawas mula sa queue delay. Ang `on_ack` ay nagpapasumite ng isang ACK; ang `on_ack_with` / `on_ack_rate` ay maaaring magdala ng karagdagang rate sample.

Ang `persistent` ng `LossSample` ay nagpapakita na hindi pa seryosuhin ang isang recovery round. Ang `on_loss` ay nagpapasumite ng packet loss; ang `on_loss_detail(sample, repeat_loss)` ay gumagamit ng `repeat_loss` upang markahan ang muling pagkawala ng retransmitted packet (LADR); ang muling pagkawala ng packet sa loob ng recovery cooldown period ay hindi muling papababa ng window.

Ang `on_timeout(now)` ay pumupuna ng inflight bytes, bumabagsak ang window sa lower bound at muling nag-e-explore. Ang `on_ecn_ce(now)` / `on_ecn_ce_cnt(now, cnt)` ay humahawak ng ECN congestion mark; ang `refund_spurious_loss(byte)` ay binubabalik ang maling-imbentaryong packet loss.

### Pagre-registro at Pagtanong ng Pagpapadala

Ang `on_sent(byte)` ay nagsasagista ng bilang ng byte na ipinasa sa network card; ang `on_sent_at(byte, now)` ay sabay na nagsasagista ng oras ng pagpapadala para sa computation ng pacing; ang `on_overhead_at` ay nagsasagista ng volume ng pagpapadala kasama ang header overhead.

Ang `decision(now)` ay nagbabalik ng `SendDecision`:

- `can_send`: kung ang inflight bytes ay mas maliit kaysa sa window.
- `pacing_delay`: gaano ka-haba pa ang paghihintay bago buksan ang susunod na pacing time window.
- `cwnd`, `inflight`: kasalukuyang window at inflight bytes.
- `burst_byte_max`: limit ng isang burst, kuha ng `min(configured limit, cwnd)`; ang `Smooth` ay pilit na sa 8 KiB. Ang caller ay kailangan pa ring kuhanin ang minimum ng path MTU at send queue headroom.

Ang `pto()` ay nagbabalik ng retransmission timeout estimate; isang segundo kung walang sample. Ang `pacing_wait_for(byte, now)` ay nagbabalik ng oras ng paghihintay upang maipadala ang tiyak na bilang ng byte.

Ang `snapshot()` ay nagbabalik ng `CongestionSnapshot`, na naglalaman ng `mode`, `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `queue_delay`, `loss_ppm`, at `state`. Ang `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `state`, at `loss_ppm` ay nagbibigay ng quick access.

### Mga Mode

| Mode        | Konsepto                                                                                          | Layunin                          |
| ----------- | ------------------------------------------------------------- | -------------------- |
| `Highspeed` | Naa-a-assess ang bandwidth at minimum RTT; probe rotation sa ProbeBw at ProbeRtt window reduction | Mga malaking file, backup        |
| `Smooth`    | Ang queue delay ay pumapalapit sa target value; peryodikong pag-refresh ng baseline RTT           | Background update, video, laro   |
| `Balanced`  | Slow start, cubic growth, RFC 9438 packet loss backoff (beta = 0.7), at recovery cooldown         | Default, general purpose         |
| `Fixed`     | Tiyak na window at tiyak na pacing rate                                                           | Limited link, deterministic test |

Ang `Highspeed` ay nag-a-adjust ng pacing batay sa delivery bandwidth, queue delay gradient, at packet loss slope. Kapag ang queue delay ay mababa sa 10 ms at hindi pumapataas, itinuturing itong random loss: ang window ay hindi gumagalaw, ang pacing ay naa-adjust tungo sa `bandwidth / (1 - loss rate)`, limit +25%; ang tunay na pagkawala ay binubuo ng selective retransmission. Kapag nakilala ang ISP token bucket clipping, nailalock ang measured rate; kapag tinanggal ang rate limit, ginagawa ang `2x → 4x → 8x` stepped probe.

Ang queue delay ng `Smooth` ay `rtt - min_rtt - ack_delay`; kapag hindi pumasa ang threshold at hindi pumapabigat ang packet loss, iniipit ang halving; ang baseline RTT ay ipinaprint sa 60-segundong window. Ang single burst limit ay fixed na 8 KiB.

Ang `Fixed` ay pinupuntahan ang ACK at packet loss sa window; ang nagbabago ay estadistika lamang; ang bagong instance ay gumagamit ng fixed rate mula sa configuration; kapag is-switch habang umiikot, patuloy ang kasalukuyang pacing rate.

### Configuration

| Field                | Default     | Kahulugan                                  |
| -------------------- | ----------- | ----------------------------- |
| `initial_cwnd`       | 12 000 byte | Initial window                             |
| `min_cwnd`           | 2 400 byte  | Lower bound ng window                      |
| `max_cwnd`           | 64 MiB      | Upper bound ng window                      |
| `pacing_gain_ppm`    | 1 000 000   | Pacing gain, sa yunit ng parts per million |
| `burst_byte_max`     | 64 KiB      | Limit ng isang burst                       |
| `target_queue_delay` | 10 ms       | Target queue delay ng `Smooth`             |

Sa `Fixed` mode, ang `pacing_gain_ppm` ay nangangahulugang fixed pacing rate, sa yunit ng bytes per second, hindi gain. Ang `sanitized()` ay pinipigil ang window at target delay sa reasonable range.

### Pag-encode/decode at Mga Numeric Tool

Ang `CongestionConfig`, `CongestionMode`, `CongestionState`, at `CongestionSnapshot` ay nagpo-process ng `Encode` at `Decode` ng [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec). Ang `Duration` ay nina-encode bilang microsecond `u64`; ang mode at state ay nina-encode bilang `u8`; ang hindi nakatalang enum value ay nagbabalik ng error. Ang `SendDecision` at `HighspeedTuning` ay lokal lamang ang paggamit, hindi kailalambitin sa wire format.

Ang `num` module ay nagbibigay ng `mul_div`, `mul_div_ppm`, `mul_div_ns`, `byte_per_sec`, na gumagamit ng 64-bit na fixed-point computation upang maiwasan ang 128-bit na software division; ang `time` module ay nagbibigay ng `micro`; ang `MinMax` ay O(1) na sliding window extreme value filter. Kung kailangan mong mag-estimate ng delivery bandwidth, puwede mong direktang gamitin ang `DeliveryRateEstimator` at `RateSample`, `PktRateState`.

## Detalye ng Performance Evaluation

${ ./bench/detail.md }
