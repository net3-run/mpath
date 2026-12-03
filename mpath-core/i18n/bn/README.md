# মাল্টি-প্যাথ নির্ভরযোগ্য ট্রান্সপোর্ট প্রোটোকল

`MpSession` একটি I/O-মুক্ত মাল্টি-প্যাথ নির্ভরযোগ্য ট্রান্সপোর্ট স্টেট মেশিন: কলার পক্ষ থেকে প্রাপ্ত ডাটাগ্রাম ও `Instant` পাস করা হয়, তারপর পাঠানোর বাকি ডাটাগ্রাম বের করা হয়। হ্যান্ডশেক, প্রতি প্যাথের স্বাধীন প্যাকেট নম্বর স্পেস, ক্রস-প্যাথ সিলেক্টিভ রিট্রান্সমিশন, স্ট্রিম স্যুডুলিং ও কনজেশন কন্ট্রোল — সবই স্টেট মেশিনের ভেতরে সম্পন্ন।

একই সেশনে স্ট্রিম অনুযায়ী `Control` / `Highspeed` / `Smooth` সেন্ড চ্যানেল নির্বাচন করা যায়, প্রতি প্যাথ হাই-স্পিড ও স্মুথ দুটি কনজেশন কন্ট্রোল চ্যানেল পরিচালনা করে; প্যাথ যোগ, অব্যাহতি, স্থানে গ্রহণ ও পুনরায় বন্ধন সম্ভব — মাল্টি-নেটওয়ার্ড কার্ড, রোয়ামিং ও ফেইলোভারের জন্য।

কোর অসিঙ্ক্রোনাস রানটাইমের উপর নির্ভরশীল নয়। ওয়্যার ফরম্যাট [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) পুনঃব্যবহার করে, কনজেশন অ্যালগরিদম [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc) পুনঃব্যবহার করে, অসিঙ্ক্রোনাস ড্রাইভার দেখুন [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) ও [hio](https://atomgit.com/net3/hio)।

## পারফরম্যান্স

${ ./bench/overview.md }

## ব্যবহার ও ইন্টারফেস

```rust
//! মেমোরি লুপব্যাক কিউতে দুটি রানটাইম-বিহীন `MpSession` পিয়ার সেটআপ করে ডেটা আদান-প্রদান দেখানো হচ্ছে।

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // এই রাউন্ডে পাঠানোর বাকি ডাটাগ্রাম বের করে, প্রতি প্যাকেট পিয়ারকে পাস করা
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

  // সার্ভার পক্ষ থেকে লোকাল পোর্ট প্রিসেট, ক্লায়েন্ট সার্ভার প্যাথ সক্রিয়ভাবে যোগ
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // রটার্ন-ট্রিপ হ্যান্ডশেক, দুই পক্ষই Active অবস্থায় পৌঁছানো পর্যন্ত
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // হাই-স্পিড অর্ডার্ড স্ট্রিম খুলে লেখা এবং সমাপ্ত করা
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // পিয়ারের রিকম্পিউটেশন ড্রাইভ করে সম্পূর্ণ চাঙ্ক বের করা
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

`new(role, cfg, local_port_li, now)` সেশন তৈরি করে; `state`, `role`, `conv`, `is_active`, `is_closed`, `peer_caps`, `peer_mtu` কানেকশন স্টেটের ক্যুয়েরি।

ডেটা ইনপুট `on_datagram(path_id, &[u8], now)` ও জিরো-কপি `on_datagram_bytes(path_id, Bytes, now)`, রিটার্ন ভ্যালু কনজিউমড বাইট সংখ্যা। ডেটা আউটপুট `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)`, অথবা `TxSink`-এর `poll_transmit_into` দিয়ে কলার পক্ষের বুফার পুজে সরাসরি লেখা। `next_timer(now)` পরবর্তী ড্রাইভার সময় ফেরত দেয়।

স্ট্রিম ইন্টারফেস: `open_stream(class, ordered)` স্ট্রিম তৈরি করে, `queue_send` / `queue_send_or_return` লেখে, `finish_stream` সেন্ড সমাপ্ত করে, `poll_chunk` থেকে `Chunk { stream, data, fin }` বের করা যায়, `set_stream_class` এক্টিভ স্ট্রিমে চ্যানেল স্থানে স্যুইচ করতে পারে।

সেশন-লেভেল নির্ভরযোগ্য-নয় ডাটাগ্রাম `max_datagram_payload`, `queue_datagram` ও `poll_datagram` দিয়ে পরিচালিত।

### প্যাথ ম্যানেজমেন্ট

`add_path` / `add_path_with_caps` / `add_path_with_meta` প্যাথ যোগ করে ও প্যাথ নম্বর ফেরত দেয়। `add_path_with_meta` অ্যাড্রেস ফ্যামিলি অনুযায়ী প্রাথমিক MTU ও প্রোব সীমা নির্বাচন করে: IPv4 ১৩৪০ বাইট থেকে শুরু, সীমা ১৪৭২; IPv6 ১২০০ বাইট থেকে শুরু, সীমা ১৪৫২, জায়ান্ট ফ্রেম হিন্ট ৮৯৭২ পর্যন্ত। `MAY_FRAGMENT` থাকলে আপওয়ার্ড প্রোব স্কিপ; ফ্র্যাগমেন্টেশন-মুক্ত সাপোর্ট হলে `on_path_emsgsize` দিয়ে জিরো RTT-তে উপরের সীমা সংকোচন, তারপর প্ল্যাটফর্ম ও ইয়ারলি-স্টপ স্টেপে আপওয়ার্ড প্রোব। ছোট প্যাকেট স্বাভাবিক কিন্তু বড় প্যাকেট ধারাবাহিকভাবে লস হলে ব্ল্যাকহোল নির্ধারণ, ১২০০-তে নামিয়ে ৩, ৮, ১৫, ৩০ সেকেন্ড ব্যাকঅফে রি-প্রোব।

- `add_path_at` নতুন লিংকে অব্যাহতি স্লট স্থানে গ্রহণ করে, লাইন প্যাকেট নম্বর স্টেট সংরক্ষিত থাকে।
- `retire_path` / `retire_stale_path` নির্দিষ্ট অথবা দীর্ঘক্ষণ সাড়া না দেওয়া প্যাথ অব্যাহতি করে, `free_path_slot_cnt` রিকোভারেবল স্লট ক্যুয়েরি করে।
- `rebind_path` অ্যাড্রেস পরিবর্তনের পর পিয়ার পুনরায় বন্ধন করে, `find_rebind_path` পুনরায় বন্ধনযোগ্য প্যাথ খুঁজে বের করে।
- `on_path_lost` প্যাথ হারানোর চিহ্নিত করে, `drain_path` ইন-ফ্লাইট প্যাকেট ড্রেনের পর বন্ধ করে।
- `register_peer_addr` / `is_known_peer` গ্রহণযোগ্য পিয়ার অ্যাড্রেসের রক্ষণাবেক্ষণ করে, `observed_addr` / `announce_observed_addr` NAT-পর্যবেক্ষিত অ্যাড্রেস পরিচালনা করে।

### স্ট্রিম, কনজেশন ও ডাটাগ্রাম

`StreamClass` তিনটি বিভাজন: `Control` (সিগন্যালিং ও ডিরেক্টরি), `Highspeed` (ফরগ্রাউন্ড ব্যাল্ক) ও `Smooth` (ব্যাকগ্রাউন্ড ও লো-লেটেন্সি); স্যুডুলিং ক্রম `Control > Highspeed > Smooth`, `Smooth`-এ স্টারভেশন প্রতিরোধের ন্যূনতম সীমা রাখা হয়। `set_congestion_mode(mode, now)` সমস্ত নন-রিলিয়েবল প্যাথের `mpath-cc` মোড পরিবর্তন করে।

`PathState` হলো `Probe`, `Active`, `Standby`, `Draining`, `Closed`, `is_live` দিয়ে পরীক্ষা করা যায় ট্রাফিক বহন করা সম্ভব কিনা। `CloseReason` স্বাভাবিক বন্ধ, টাইমআউট, বিজি, প্রোটোকল এরর, প্রত্যাখ্যান, ভার্সন মISMATCH ও সেশন মISMATCH ইত্যাদি নির্ধারণ করে।

### পর্যবেক্ষণ

`stats()` `SessionStats` ফেরত দেয়, যার মধ্যে স্টেট, সেশন নম্বর, প্যাথ সংখ্যা, এক্টিভ প্যাথ সংখ্যা, উইন্ডো ও ইন-ফ্লাইট বাইট, ডেলিভারি রেট ও পেসিং রেট, ন্যূনতম `srtt`, সর্বোচ্চ কিউইং ডিলে, সর্বনিম্ন প্যাকেট লস রেট, রিট্রান্সমিশন প্যাকেট সংখ্যা, রিসিভ বুফার ও সেন্ড কিউ।

`path_stat_into(&mut Vec<PathStat>)` প্যাথ-প্রতি স্ন্যাপশট পূরণ করে, ফিল্ড: `link_idx`, `slot`, `state`, `reliable`, `ipv6`, `remote`, `srtt_us`, `loss_ppm`, `cwnd`, `inflight`, `delivered`, `rx_byte`, `mtu`। `path_bind`, `path_mtu`, `path_srtt`, `path_delivered`, `path_rx_byte` একক আইটেম ক্যুয়েরি প্রদান করে।

### ওয়্যার ফরম্যাট ও FEC

`wire` মডিউল ১১ বাইট প্যাকেট হেডার, কম্পোজ্যাবল ফ্রেম, `AckFrame` / `SackRange`, `Hello` / `HelloAck`, `CloseReason` ও `PacketKind` ইত্যাদি টাইপ এক্সপোর্ট করে, সেশন ছাড়াই প্যাকেট নির্মাণ বা পরীক্ষা করা যায়।

`fec` মডিউল `FecEncoder`, `FecDecoder` ও `FecParityFrame` এক্সপোর্ট করে, সেশনের বাইরে গ্রুপড ফরওয়ার্ড এরেকশন প্রদান করে; `MpConfig`-এর `fec_group_len` ও `fec_parity_cnt` সেশন-ইন্টার্নাল ডিফল্ট অনুপাত নিয়ন্ত্রণ করে।

### কনফিগারেশন

| ক্ষেত্র                            | ডিফল্ট মান     | অর্থ                                |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472    | প্রাথমিক ও সর্বোচ্চ MTU             |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB | সেশন উইন্ডো                         |
| `path_max`                         | 32             | প্যাথ সর্বোচ্চ                      |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16      | ডিলে ও কম-ফ্রিকোয়েন্সি কনফার্মেশন  |
| `keepalive` / `idle_timeout`       | 15 s / 60 s    | কিপ-আলিভ ও আইডল টাইমআউট             |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0          | FEC গ্রুপ ও প্যারিটি প্যাকেট সংখ্যা |
| `cc`                               | ডিফল্ট         | প্যাথ কনজেশন কন্ট্রোল কনফিগ         |

## পারফরম্যান্স বেঞ্চমার্ক বিস্তারিত

${ ./bench/detail.md }
