# বহু-পথ নির্ভৰযোগ্য সংবহন প্ৰট'কল

`MpSession` হৈছে I/O-ৰহিত বহু-পথ নির্ভৰযোগ্য সংবহন অৱস্থা-যন্ত্ৰ: ডাকবাৰ্তকৰই পোৱা ডাটাগ্ৰাম আৰু `Instant` দিষে, আৰু প্ৰেৰণবলী ডাটাগ্ৰামবোৰ উলিয়াই লয়। হেণ্ডশেক, প্ৰতি-পথৰ স্বতন্ত্ৰ পেকেট নম্বৰ ক্ষেত্ৰ, পথ-উত্তৰনিৰ্বাচনমূলক পুনঃপ্ৰেৰণ, প্ৰবাহ সমন্বয় আৰু সংকট নিয়ন্ত্ৰণ – সকলো অৱস্থা-যন্ত্ৰৰ ভিতৰত সম্পন্ন হয়।

একেটা সেশনত প্ৰবাহ অনুসৰি `Control` / `Highspeed` / `Smooth` প্ৰেৰণ চ্যানেল বাছনি কৰিব পাৰি; প্ৰতিটো পথত উচ্চগতি আৰু মসৃণ দুটা সংকট নিয়ন্ত্ৰণ চ্যানেল ৰখা হয়; পথ যোগ কৰিব, নিৰ্বৰ্তন কৰিব, অৱস্থানত দখল কৰিব আৰু পুনৰ-বন্ধন কৰিব পাৰি – বহু-নেটকাৰ্ড, ৰোৱিং আৰু ফেইল'ভৰৰ বাবে।

মূল অংশ অসিঙ্ক্ৰোন ৰাণটাইমত অনিৰ্ভৰশীল নহয়। ৰাইৰ ফৰমেটত [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) পুনৰব্যৱহাৰ কৰা হয়, সংকট অলগৰিদমত [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc) পুনৰব্যৱহাৰ কৰা হয়, অসিঙ্ক্ৰোন ড্ৰাইভাৰ দেখা যায় [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) আৰু [hio](https://atomgit.com/net3/hio) ত।

## পৰফৰ্মেন্স

${ ./bench/overview.md }

## ব্যৱহাৰ আৰু ইণ্টাৰফেছ

```rust
//! মেমেৰি ৰিলপ চিউত দুটা ৰাণটাইম-ৰহিত `MpSession` প্ৰতিপক্ষ স্থাপন কৰি তেজ্জীয় পৰিৱৰ্তনৰ প্ৰদৰ্শন।

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // এই পৰিৱৰ্তনৰ প্ৰেৰণবলী ডাটাগ্ৰামবোৰ উলিওৱা, প্ৰতি-পেকেট প্ৰতিপক্ষক দিয়া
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

  // ছেৰ্ভাৰে স্থানীয় প'ৰ্ট আগতে স্থিৰ কৰি, ক্লেণ্টে সক্ৰিয়ভাৱে ছেৰ্ভাৰ পথ যোগ কৰে
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // ৰাইণ্ড-ট্ৰিপ হেণ্ডশেক, দুয়োফালে Active পৰ্যাযত প্ৰৱেশ নকৰা তেতিয়ালৈকে
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // উচ্চগতি ক্ৰম-যুক্ত স্ট্ৰীম খুলি, লিখি আৰু সমাপ্ত কৰি
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // প্ৰতিপক্ষৰ পুনৰগঠন ড্ৰাইভ কৰি, সম্পূৰ্ণ চাংক উলিওৱা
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

`new(role, cfg, local_port_li, now)` ৰে সেশন সৃষ্টি কৰা হয়; `state`, `role`, `conv`, `is_active`, `is_closed`, `peer_caps`, `peer_mtu` ৰে সংযোগ অৱস্থা জুখি চোৱা হয়।

ডাটা প্ৰবেশমুখ হৈছে `on_datagram(path_id, &[u8], now)` আৰু জেৰ'-'কপীৰ `on_datagram_bytes(path_id, Bytes, now)`, উলিওৱা মান হৈছে খৰচ কৰা বাইট সংখ্যা। ডাটা প্ৰস্থানমুখ হৈছে `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)`, অথবা `TxSink`-ৰ `poll_transmit_into` ৰে ডাকবাৰ্তকৰৰ বুফাৰ পুলত অৱস্থানত লিখা। `next_timer(now)`-ই পৰৱৰ্তী প্ৰেৰণ-প্ৰয়োজনীয় মুহূৰ্ত উলিওৱা।

স্ট্ৰীম ইণ্টাৰফেছ: `open_stream(class, ordered)` ৰে স্ট্ৰীম সৃষ্টি, `queue_send` / `queue_send_or_return` ৰে লিখি, `finish_stream` ৰে প্ৰেৰণ সমাপ্ত, `poll_chunk` ৰে `Chunk { stream, data, fin }` উলিওৱা, `set_stream_class` ৰে সক্ৰিয় স্ট্ৰীমত চ্যানেল অৱস্থানত সলনি কৰিব পাৰি।

সেশন-স্তৰৰ নির্ভৰ-অযোগ্য ডাটাগ্ৰাম `max_datagram_payload`, `queue_datagram` আৰু `poll_datagram`-ৰ দ্বাৰা পৰিচালনা কৰা হয়।

### পথ প্ৰশাসন

`add_path` / `add_path_with_caps` / `add_path_with_meta` ৰে পথ যোগ কৰি পথ নম্বৰ উলিওৱা হয়। `add_path_with_meta`-ই ঠিকনা পৰিয়াল অনুসৰি আৰম্ভিক MTU আৰু অনুসন্ধান সীমা বাছনি কৰে: IPv4-ত 1340 বাইটৰ পৰা আৰম্ভ, সৰ্বাধিক 1472, IPv6-ত 1200 বাইটৰ পৰা আৰম্ভ, সৰ্বাধিক 1452, জাষ্টৰং ইংগিত 8972 লৈকে যাব পাৰে। `MAY_FRAGMENT` থাকিলে উৰ্ধমুখী অনুসন্ধান টপকি যায়; অবিভাজ্য সমৰ্থন কৰিলে `on_path_emsgsize`-ৰে জেৰ' RTT-ত সৰ্বাধিক সীমা সংকোচন কৰে, তাৰ পিছত পৰৱৰ্তী আৰু প্ৰাৰম্ভিক-বিতৰণ পদক্ষেপত ওপৰলৈ অনুসন্ধান কৰে। সৰু পেকেট স্বাভাৱিক কিন্তু ডাঙৰ পেকেট ক্ৰমশঃ হেৰাই গলে কলাহল যোৰণা বুলি নিৰ্ধাৰণ কৰি, 1200 লৈকি কমে আৰু 3, 8, 15, 30 ছেকেণ্ডৰ ব্যাক'অফত পুনঃপ্ৰণোদন কৰে।

- `add_path_at`-ৰে নতুন লিংকৰে নিৰ্বৰ্তন চ'টখন অৱস্থানত দখল কৰে, লাইন পেকেট নম্বৰ অৱস্থা সংৰক্ষণ কৰি।
- `retire_path` / `retire_stale_path` ৰে নিৰ্দিষ্ট বা দীৰ্ঘসময় উত্তৰ-দান-ৰহিত পথ নিৰ্বৰ্তন কৰা হয়, `free_path_slot_cnt` ৰে পুনৰুদ্ধাৰ্য চ'ট সংখ্যা জুখি চোৱা হয়।
- `rebind_path`-ৰে ঠিকনা সলনি হোৱাৰ পিছত প্ৰতিপক্ষ পুনৰ-বন্ধন কৰা হয়, `find_rebind_path`-ৰে পুনৰ-বন্ধনযোগ্য পথ বিচাৰি উলিওৱা হয়।
- `on_path_lost`-ৰে পথ হেৰাই গৈছে বুলি চিহ্নিত কৰা হয়, `drain_path`-ৰে চলিত পেকেটবোৰ খালী কৰাৰ পিছত সেন্দৰি কৰা হয়।
- `register_peer_addr` / `is_known_peer` ৰে গ্ৰহণযোগ্য প্ৰতিপক্ষ ঠিকনা ৰখা হয়, `observed_addr` / `announce_observed_addr` ৰে NAT পৰ্যবেক্ষণ ঠিকনা সঁচালনা কৰা হয়।

### স্ট্ৰীম, সংকট আৰু ডাটাগ্ৰাম

`StreamClass`-ত `Control` (চিগনেল আৰু ক্যাটালাগ), `Highspeed` (সামনাপৰ্যায় ব্যাচ) আৰু `Smooth` (পৰেৰা আৰু কম বিলম্ব) বিভাজন কৰা; সমন্বয় ক্ৰম হৈছে `Control > Highspeed > Smooth`, `Smooth`-ত কৰা-টেল-প্ৰতিৰোধ ন্যূনতম সংৰক্ষিত। `set_congestion_mode(mode, now)`-ৰে সকলো নির্ভৰ-অযোগ্য পথত `mpath-cc` মোড সলনি কৰা হয়।

`PathState` হৈছে `Probe`, `Active`, `Standby`, `Draining`, `Closed`; `is_live`-ৰে আৱিৰ্ণ ট্ৰাফিক বহন কৰিব পাৰে নে নহয় সেইটো নিৰ্ধাৰণ কৰা হয়। `CloseReason`-ৰে স্বাভাৱিক সেন্দৰনি, টাইম-আউট, ব্যস্ত, প্ৰট'কল ত্ৰুটি, প্ৰত্যাখ্যান, সংস্কৰণ অসংগতি আৰু সেশন অসংগতি আদিলৈ পাৰ্থক্য দেখুওৱা হয়।

### পৰ্যবেক্ষণ

`stats()`-ই `SessionStats` উলিওৱা, যাত অৱস্থা, সেশন নম্বৰ, পথ সংখ্যা, সক্ৰিয় পথ সংখ্যা, উইণ্ড' আৰু চলিত বাইট, পৰিৱৰ্তন হাৰ আৰু পেছিং হাৰ, ন্যূনতম `srtt`, সৰ্বাধিক ৰেইং বিলম্ব, সৰ্বশেষ ল'ছৰেট, পুনঃপ্ৰেৰিত পেকেট সংখ্যা, গ্ৰহণ বুফাৰ আৰু প্ৰেৰণ ৰাইণ্ড থাকে।

`path_stat_into(&mut Vec<PathStat>)`-ৰে প্ৰতি-পথ স্ন্যাপছহট পূৰণ কৰা হয়, ক্ষেত্ৰবোৰত `link_idx`, `slot`, `state`, `reliable`, `ipv6`, `remote`, `srtt_us`, `loss_ppm`, `cwnd`, `inflight`, `delivered`, `rx_byte`, `mtu` থাকে। `path_bind`, `path_mtu`, `path_srtt`, `path_delivered`, `path_rx_byte` ৰে একক প্ৰকীৰ্তনা প্ৰদান কৰে।

### ৰাইৰ ফৰমেট আৰু FEC

`wire` ম'ডুলে ১১ বাইটৰ পেকেট হেডাৰ, সমন্বয়যোগ্য ফ্ৰেম, `AckFrame` / `SackRange`, `Hello` / `HelloAck`, `CloseReason` আৰু `PacketKind` প্ৰভেদৰ মূলবোৰ প্ৰকাশ কৰে, সেশনৰ পৰা পৃথকে পেকেট নিৰ্মাণ বা পৰীক্ষা কৰিব পাৰি।

`fec` ম'ডুলে `FecEncoder`, `FecDecoder` আৰু `FecParityFrame` প্ৰকাশ কৰে, সেশনৰ বাহিৰত গোট-ফ'ৱাৰ্ড ত্ৰুটি সংশোধন প্ৰদান কৰে; `MpConfig`-ৰ `fec_group_len` আৰু `fec_parity_cnt`-ই সেশন-ভিতৰতৰ মূল অনুপাত নিয়ন্ত্ৰণ কৰে।

### সংলগ্ন

| ক্ষেত্ৰ                            | মূলমূখ্য মান   | অৰ্থ                                 |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472    | আৰম্ভিক আৰু সৰ্বাধিক MTU             |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB | সেশন উইণ্ড'                          |
| `path_max`                         | 32             | পথ সৰ্বাধিক                          |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16      | বিলম্ব আৰু কম-ফ্ৰিকেন্সি প্ৰত্যুত্তৰ |
| `keepalive` / `idle_timeout`       | 15 s / 60 s    | ৰখি-জাগা আৰু অব্যবহৃত টাইম-আউট       |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0          | FEC গোট আৰু পৰিচয় পেকেট সংখ্যা      |
| `cc`                               | মূলমূখ্য       | পথ সংকট নিয়ন্ত্ৰণ সংলগ্ন            |

## পৰফৰ্মেন্স পৰীক্ষা বিবৰণ

${ ./bench/detail.md }
