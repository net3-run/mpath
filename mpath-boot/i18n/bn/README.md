# ডুয়াল-স্ট্যাক পাঞ্চিং এবং মাল্টিপাথ বুটস্ট্র্যাপিং

`mpath-boot` মাল্টিপাথ অ্যাপ্লিকেশনের সংযোগ-স্থাপন প্রবাহকে একটি স্বতন্ত্র বুটস্ট্র্যাপিং স্তর হিসেবে বিমূর্ত করে: STUN রিফ্লেকশন, পাবলিক নেটওয়ার্ক এবং ওভারলে/অভ্যন্তরীণ নেটওয়ার্কের চার-চ্যানেল সমবর্তী পাঞ্চিং, UDP রেসিং, TCP একযোগে খোলা এবং নেটওয়ার্ক বিচ্ছিন্ন হলে পোর্ট পরিবর্তন করে রোমিং; এটি [msync](https://atomgit.com/net3/mpath/tree/main/msync) এবং [bbb](https://atomgit.com/net3/mpath/tree/main/bbb) দ্বারা শেয়ার করা হয়।

নিম্নস্তরে [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip), [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) এবং [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) ব্যবহার করে।

ক্লায়েন্ট RFC 8305 অনুযায়ী সমবর্তী ফলব্যাক করে: UDP পাঞ্চিং শুরুর 200 ms পরে সমস্ত TCP প্রার্থীকে একযোগে ডায়াল করে, যে আগে সফল হয় সেটিই জয়ী হয়, এবং UDP বাধাগ্রস্ত হলে আর পুরো পাঞ্চিং উইন্ডো অপেক্ষা করে না। ক্যান্ডিডেট প্রোফাইল প্রথমে স্থানীয় ইন্টারফেস স্ক্যান করে, পাবলিক বা ULA IPv6 না থাকলে v6 STUN এড়িয়ে যায়।

## ব্যবহার ও ইন্টারফেস

```rust
//! শেয়ার্ড পোর্ট ভিউ, ডুয়াল-স্ট্যাক ক্যান্ডিডেট প্রোফাইল এবং প্লেইন/অবফাসকেটেড ক্যারিয়ার নির্মাণের ডেমো।

use std::net::{IpAddr, Ipv4Addr};

use hio::Runtime;
use mpath_boot::{
  BootPortSpec, CLIENT_GLARE_NONCE, ObfsCarrier, PlainCarrier, SharedBootPool, extract_tcp_addr_li,
  extract_udp_addr_li,
};
use mpath_obfs::ObfsKey;

fn main() -> aok::Result<()> {
  let rt = Runtime::new()?;
  rt.block_on(async {
    // সাধারণ চার-লেন UDP পোর্ট এবং TCP লিসেনিং পোর্টের সারসংক্ষেপ
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // পিয়ারের কাছে দৃশ্যমান IP-এর জন্য পাঞ্চিং ক্যান্ডিডেট প্রোফাইল তৈরি করুন, এবং UDP/TCP ঠিকানার তালিকা বের করুন
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // পরবর্তী সংযোগ স্থাপনে নির্বাচনের জন্য জিরো-কনফিগ প্লেইন বা অবফাসকেটেড ক্যারিয়ার
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### ট্রান্সপোর্ট ক্যারিয়ার

- `PlainCarrier`: সরাসরি `HioLink`-এর প্লেইনটেক্সট UDP/TCP ট্রান্সপোর্ট ব্যবহার করে।
- `ObfsCarrier`: প্রতিটি UDP/TCP সাবপাথের জন্য `ObfsLink` প্রয়োগ করে, শেয়ার্ড পোর্ট ডিমাল্টিপ্লেক্সিং-এর সাথে খাপ খায়।
- `AeadCarrier`: দিকনির্দেশক AES-256-GCM ক্যারিয়ার; দুটি কী-সিডিউল কেবল একবার প্রসারিত হয় এবং `Rc`-এর মাধ্যমে সমস্ত পাঞ্চিং সকেটে শেয়ার করা হয়।

### পোর্ট পুল এবং ক্যান্ডিডেট প্রোফাইল

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: পাবলিক এবং ওভারলে নেটওয়ার্কের v4/v6 সমবর্তী চ্যানেল বাইন্ড করে, এবং STUN রিফ্লেকশন সম্পন্ন করে।
- `SharedBootPool`: ডেমন প্রক্রিয়ার STUN ম্যাপিং, স্থানীয় নেটওয়ার্ক কার্ড ভিউ এবং লিসেনিং পোর্ট ক্যাশ করে; `fetch_refresh` / `apply_refresh` লক-মুক্ত ব্যাকগ্রাউন্ড ইনক্রিমেন্টাল রিফ্রেশ সমর্থন করে।
- গেটওয়ে পোর্ট ম্যাপিং: চালু হওয়ার সাথে সাথেই ডিফল্ট গেটওয়ে সনাক্ত করে, RFC 6886 NAT-PMP / RFC 6887 PCP অনুযায়ী UDP/TCP লিজের জন্য আবেদন করে, ব্যাকগ্রাউন্ডে লিজের মেয়াদ অনুসারে নবায়ন করে এবং ডেস্ট্রাক্টরের সময় মুক্তি দেয়। প্রতিটি অনুরোধে সংক্ষিপ্ত টাইমআউট থাকে; গেটওয়ে না থাকলে বা CI পরিবেশে বুটিং বাধাগ্রস্ত হয় না।

### সংযোগ স্থাপন, পুনঃব্যবহার এবং রোমিং

- `boot_client_p2p` / `boot_server_p2p`: একক-সেশান পয়েন্ট-টু-পয়েন্ট ডুয়াল-স্ট্যাক সংযোগ স্থাপন এবং ব্যাকগ্রাউন্ড পাঞ্চিং হট অ্যাগ্রিগেশন।
- `boot_mux_client` / `mux_daemon_spray`: শেয়ার্ড ডেমন পোর্টে মাল্টি-সেশান অবফাসকেটেড সংযোগ স্থাপন, সিমেট্রিক NAT সমন্বিত স্প্রে এবং TCP একযোগে খোলা (`obfs_tcp_sim_open`)।
- `roam_obfs_udp`: নেটওয়ার্ক পরিবর্তনের পরে নতুন UDP পোর্ট দিয়ে প্রোব করে এবং বর্তমান মাল্টিপাথ সেশানগুলো মাইগ্রেট করে।
