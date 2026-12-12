# မulti-path reliable transmission protocol

`MpSession` သည် I/O မပါသော မulti-path reliable transmission state machine ဖြစ်သည်။ caller က လက်ခံရသော datagram နှင့် `Instant` ကို input ပေးပြီး တင်ပြရမည့် datagram များကို output ထုတ်ယူသည်။ handshake၊ path တစ်ခုချင်းစီ၏ independent packet number space၊ cross-path selective retransmission၊ flow scheduling နှင့် congestion control များအားလုံး state machine အတွင်းတွင် ဖြစ်ပေါ်ကြီးသည်။

session တစ်ခုအတွင်း flow အလိုအလျောက် `Control` / `Highspeed` / `Smooth` transmission channel များကို ရွေးချယ်နိုင်သည်၊ path တစ်ခုချင်းစီအတွက် high-speed နှင့် smooth congestion control channel (၂) ခုကို ထိန်းသိမ်းထားသည်။ path များကို ထပ်ထည့်၊ retire၊ in-place takeover နှင့် rebind လုပ်နိုင်ပြီး multi-NIC၊ roaming နှင့် failover အတွက် အသုံးပြုသည်။

core သည် async runtime အပေါ် မမူတည်ပါ။ wire format ကို [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) ဖြင့် ပြန်သုံးစွဲပြီး၊ congestion algorithm ကို [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc) ဖြင့် ပြန်သုံးစွဲသည်၊ async driver ကို [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) နှင့် [hio](https://atomgit.com/net3/hio) တွင် ကြည့်ပါ။

## Performance

${ ./bench/overview.md }

## အသုံးပြုမှုနှင့် အင်တာဖေ့စ်

```rust
//! memory loopback queue အပေါ်တွင် runtime မပါသော `MpSession` peer (၂) ခုကို တည်ဆောက်ပြီး data များကို exchange လုပ်ရန် ဟောပြပါ။

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // လက်ရှိ round တွင် တင်ပြရမည့် datagram များကို ထုတ်ယူပြီး packet တစ်ခုချင်းစီကို peer ထံသို့ ပေးစွက်သည်
  let mut q = VecDeque::new();
  src.poll_transmit(now, &mut |_, buf| {
    q.push_back(buf.to_vec());
    buf.len()
  });
  while let Some(pkt) = q.pop_front() {
    if dst.path_cnt() == 0 && (dst.role() == Role::Server || dst.is_known_peer(src_addr)) {
      let _ = dst.add_path_with_caps(0, src_addr, LinkCaps::NONE, now);
    }
    let _ = dst.on_datagram(0, &pkt, now);
  }
}

fn main() -> aok::Result<()> {
  let mut now = Instant::now();
  let cli_addr = LinkAddr::loopback_v4(40001);
  let srv_addr = LinkAddr::loopback_v4(40002);

  // server ဘက်တွင် local port ကို ကြိုတင် setup လုပ်ပြီး၊ client ဘက်က server path ကို တိကျစွာ ထည့်သည်
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // handshake ကို တစ်သွားပြန်လာ လုပ်ဆောင်ပြီး အဘက်ဘက်လုံး Active state သို့ ရောက်သွားသည့်အထိ ဆက်လုပ်သည်
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // high-speed ordered flow ကို ဖွင့်ပြီး ဖော်ပြကာ ပြီးဆုံးစေသည်
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // peer ကို reassembly ဖြစ်စေပြီး complete chunk များကို ထုတ်ယူသည်
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if let Some(chunk) = server.poll_chunk() {
      assert_eq!(chunk.data.as_ref(), b"hello mp");
      break;
    }
    now += Duration::from_millis(2);
  }

  client.close(CloseReason::Normal, now);
  pump(&mut client, &mut server, cli_addr, now);
  Ok(())
}
```

### `MpSession`

`new(role, cfg, local_port_li, now)` သည် session ကို ဖန်တီးသည်။ `state`၊ `role`၊ `conv`၊ `is_active`၊ `is_closed`၊ `peer_caps`၊ `peer_mtu` များသည် connection state ကို query လုပ်သည်။

data input သည် `on_datagram(path_id, &[u8], now)` နှင့် zero-copy `on_datagram_bytes(path_id, Bytes, now)` များဖြစ်ပြီး၊ return value သည် consume လုပ်သော byte အရေအတွက်ဖြစ်သည်။ data output သည် `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)` ဖြစ်ပြီး၊ သို့မဟုတ် `TxSink` ကိုယ်စား၍ `poll_transmit_into` ဖြင့် caller buffer pool တွင် in-place write လုပ်သည်။ `next_timer(now)` သည် နောက်ထပ် drive လုပ်ရန် လိုအပ်သော time ကို return လုပ်သည်။

Flow API: `open_stream(class, ordered)` သည် flow ကို ဖန်တီးသည်၊ `queue_send` / `queue_send_or_return` ဖြင့် ဖော်ပြသည်၊ `finish_stream` ဖြင့် send ကို ပြီးဆုံးစေသည်၊ `poll_chunk` ဖြင့် `Chunk { stream, data, fin }` ကို ထုတ်ယူသည်၊ `set_stream_class` ဖင့် active flow အတွက် in-place channel switch လုပ်နိုင်သည်။

session-level unreliable datagram များကို `max_datagram_payload`၊ `queue_datagram` နှင့် `poll_datagram` များဖြင့် handle လုပ်သည်။

### Path management

`add_path` / `add_path_with_caps` / `add_path_with_meta` သည် path များကို ထပ်ထည့်ပြီး path ID ကို return လုပ်သည်။ `add_path_with_meta` သည် address family အလိုအလျောက် initial MTU နှင့် probe upper limit ကို ရွေးချယ်သည်။ IPv4 သည် byte 1340 မှ စပြီး upper limit 1472၊ IPv6 သည် byte 1200 မှ စပြီး upper limit 1452၊ jumbo frame hint သည် 8972 အထိ ရောက်နိုင်သည်။ `MAY_FRAGMENT` ပါဝင်ပါက upward probe ကို skip လုပ်သည်။ fragmentation မလုပ်နိုင်ပါက `on_path_emsgsize` ဖင့် zero RTT upper-bound narrow လုပ်ပြီး၊ zone-specific နှင့် early-stop step size ဖင့် upward probe ဆက်လုပ်သည်။ small packets normal ဖြစ်ပြီး large packets တစ်ဆက်တည်း drop ဖြစ်နေပါက blackhole ဟု ခွဲခြားပြီး 1200 သို့ လျှော့ချကာ 3၊ 8၊ 15၊ 30 စက္ကန့် backoff ဖင့် re-probe လုပ်သည်။

- `add_path_at` သည် new link ဖင့် retired slot ကို in-place takeover လုပ်ပြီး line packet number state ကို ထိန်းသိမ်းထားသည်။
- `retire_path` / `retire_stale_path` သည် specific path သို့မဟုတ် extended period တစ်လျှောက် response မရှိသော path များကို retire လုပ်သည်၊ `free_path_slot_cnt` ဖင့် reclaimable slot အရေအတွက်ကို query လုပ်နိုင်သည်။
- `rebind_path` သည် address ပြောင်းလဲပြီးနောက် peer ကို rebind လုပ်သည်၊ `find_rebind_path` ဖင့် rebind လုပ်နိုင်သော path များကို ရှာဖွေသည်။
- `on_path_lost` သည် path မျက်ရောက်သည်ဟု mark လုပ်သည်၊ `drain_path` သည် in-transit packets များကို drain ပြီးမှ close လုပ်သည်။
- `register_peer_addr` / `is_known_peer` သည် acceptable peer address များကို ထိန်းသိမ်းသည်၊ `observed_addr` / `announce_observed_addr` သည် NAT observed address များကို handle လုပ်သည်။

### Flow, congestion နှင့် datagram

`StreamClass` သည် `Control` (signaling နှင့် directory)၊ `Highspeed` (foreground batch) နှင့် `Smooth` (background နှင့် low-latency) အဖြစ် ခွဲထားသည်။ scheduling priority သည် `Control > Highspeed > Smooth` ဖစ်ပြီး၊ `Smooth` အတွက် starvation-prevention minimum ကို reserve လုပ်ထားသည်။ `set_congestion_mode(mode, now)` ဖင့် reliable မဟုတ်သော path အားလုံးအတွက် `mpath-cc` ပုံစံကို switch လုပ်သည်။

`PathState` သည် `Probe`၊ `Active`၊ `Standby`၊ `Draining`၊ `Closed` များဖြစ်ပြီး၊ `is_live` ဖင့် ယခု traffic carry ဆက်လုပ်နိုင်/မလုပ်နိုင် ကို ခွဲခြားသည်။ `CloseReason` သည် normal close၊ timeout၊ busy၊ protocol error၊ reject၊ version mismatch နှင့် session mismatch များကို ခွဲခြားသည်။

### Observability

`stats()` သည် `SessionStats` ကို return လုပ်ပြီး၊ state၊ session ID၊ path အရေအတွက်၊ active path အရေအတွက်၊ window နှင့် in-transit bytes၊ delivery rate နှင့် pacing rate၊ minimum `srtt`၊ maximum queuing delay၊ worst packet loss rate၊ retransmitted packet count၊ receive buffer နှင့် send queue များ ပါဝင်သည်။

`path_stat_into(&mut Vec<PathStat>)` သည် path တစ်ခုချင်းစီ၏ snapshot ကို fill လုပ်ပြီး၊ fields များတွင် `link_idx`၊ `slot`၊ `state`၊ `reliable`၊ `ipv6`၊ `remote`၊ `srtt_us`၊ `loss_ppm`၊ `cwnd`၊ `inflight`၊ `delivered`၊ `rx_byte`၊ `mtu` ပါဝင်သည်။ `path_bind`၊ `path_mtu`၊ `path_srtt`၊ `path_delivered`၊ `path_rx_byte` များသည် single-item query များကို ပေးစွက်သည်။

### Wire format နှင့် FEC

`wire` module သည် byte (၁၁) packet header၊ composable frames၊ `AckFrame` / `SackRange`၊ `Hello` / `HelloAck`၊ `CloseReason` နှင့် `PacketKind` စသော type များကို export လုပ်ပြီး၊ session မှ independent packet construction သို့မဟုတ် validation လုပ်နိုင်သည်။

`fec` module သည် `FecEncoder`၊ `FecDecoder` နှင့် `FecParityFrame` များကို export လုပ်ပြီး၊ session အပြင် group-based forward error correction ပေးစွက်သည်။ `MpConfig` တွင် `fec_group_len` နှင့် `fec_parity_cnt` များသည် session အတွင်း default ratio ကို control လုပ်သည်။

### Configuration

| ဖီးလ်                               | ပုံမှန်တန်ဖိုး     | အဓိပ္ပာယ်           |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472    | Initial နှင့် upper-limit MTU            |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB | Session window                           |
| `path_max`                         | 32             | Path upper limit                         |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16      | Delayed နှင့် rate-limited ACK           |
| `keepalive` / `idle_timeout`       | 15 s / 60 s    | Keep-alive နှင့် idle timeout            |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0          | FEC group size နှင့် parity packet count |
| `cc`                               | ပုံမှန်         | လမ်းကြောပိတ်ဆို့မှု ထိန်းချုပ်မှု ပုံသေန့် |

## စွမ်းဆောင်ရည် အကဲဖြတ်မှု အသေးစိတ်အချက်အလက်

${ ./bench/detail.md }
