# দ্বি-স্তৰ প্ৰহাৰ আৰু বহু-পথ সূচনা

`mpath-boot`-এ বহু-পথ এপ্লিকেচনৰ সংযোগ স্থাপন প্ৰক্ৰিয়াক স্বতন্ত্ৰ সূচনা স্তৰত ৰূপান্তৰিত কৰে: STUN প্ৰতিচ্ছবি, জনসাৰ্বজনীন নেট আৰু ৰভাৰ'ড/আভ্যন্তৰীণ নেটৰ চাৰি-ৰেল সমান্তৰাল প্ৰহাৰ, UDP প্ৰতিযোগিতা, TCP একেলৈ খোলা আৰু নেট বিচ্ছিন্নত পৰ্ত পৰিৱৰ্তন পৰিভ্ৰমণ, [msync](https://atomgit.com/net3/mpath/tree/main/msync) আৰু [bbb](https://atomgit.com/net3/mpath/tree/main/bbb) ৰ সহ-ব্যৱহাৰৰ বাবে।

মূল স্তৰত [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip), [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) আৰু [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) ব্যৱহাৰ কৰা হয়।

ক্লাইন্টে RFC 8305 অনুসৰি সমান্তৰালভাৱে পিছলৈ ঘূৰাই: UDP প্ৰহাৰ আৰম্ভৰ 200 ms পিছত সকলো TCP প্ৰাৰ্থকীৰ লগত একেলৈ ডায়াল কৰা হয়, প্ৰথমে সফল হোৱাটোই জিক, UDP আৱদ্ধ হ'লে সম্পূৰ্ণ প্ৰহাৰ উইণ্ডোৰ অপেক্ষা কৰা নহয়। প্ৰাৰ্থকী পৰিচয় প্ৰথমে স্থানীয় ইণ্টাৰফেচ স্কেন কৰে, জনসাৰ্বজনীন নেট বা ULA IPv6 নাথাকিলে v6 STUN পাব কৰা হয়।

## ব্যৱহাৰ আৰু ইণ্টাৰফেচ

```rust
//! সহ-পৰ্ত দৃশ্য, দ্বি-স্তৰ প্ৰাৰ্থকী পৰিচয় আৰু প্ৰস্ফুট/লুকানো মাধ্যম গঠনৰ প্ৰদৰ্শন।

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
    // সহ-ব্যৱহাৰ চাৰি-ৰেল UDP পৰ্ত আৰু TCP শ্ৰৱণ পৰ্তৰ সমষ্টি
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // প্ৰতিপক্ষৰ দৃশ্যমান IP ৰ বাবে প্ৰহাৰ প্ৰাৰ্থকী পৰিচয় গঠন, আৰু UDP/TCP ঠিকনা তালিকা নিষ্কাশন
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // পিছৰ সংযোগ বাছনিৰ বাবে জেৰো-কনফিগ প্ৰস্ফুট বা লুকানো মাধ্যম
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### প্ৰেৰণ মাধ্যম

- `PlainCarrier`: `HioLink` ৰ প্ৰস্ফুট UDP/TCP প্ৰেৰণ প্ৰত্যক্ষভাৱে ব্যৱহাৰ কৰা হয়।
- `ObfsCarrier`: প্ৰতিটো UDP/TCP উপ-পথত `ObfsLink` প্ৰয়োগ কৰা হয়, সহ-পৰ্ত ডি-মাল্টিপ্লেক্সিংৰ সৈতে মানসম্পন্ন।
- `AeadCarrier`: দিশনিৰ্ধাৰিত AES-256-GCM মাধ্যম, দুটা চিম নিৰ্দেশনা শুধু এবাৰ প্ৰসাৰিত কৰা হয় আৰু `Rc`-ৰ জৰিয়তে সকলো প্ৰহাৰ স'কেটত সহ-ব্যৱহাৰ কৰা হয়।

### পৰ্ত পুল আৰু প্ৰাৰ্থকী পৰিচয়

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: জনসাৰ্বজনীন নেট আৰু ৰভাৰ'ড নেটৰ v4/v6 সমান্তৰাল চানেল বন্ধন, আৰু STUN প্ৰতিচ্ছবি সম্পূৰ্ণ কৰা হয়।
- `SharedBootPool`: গাৰ্ডিয়ান প্ৰক্ৰিয়াৰ STUN মেপ্পিং, স্থানীয় নেটকাৰ্ড দৃশ্য আৰু শ্ৰৱণ পৰ্তৰ কেশৰন; `fetch_refresh` / `apply_refresh`-এ ল'ক-হীন পেছ-প্ৰক্ৰিয়াত বৃদ্ধিৰূপে পুনৰ্নৱীকৰণৰ সহায় কৰে।
- গেটওয়ে পৰ্ত মেপ্পিং: সূচনাতই সূচকীয় গেটওয়েৰ অনুসন্ধান কৰা হয়, RFC 6886 NAT-PMP / RFC 6887 PCP অনুসৰি UDP/TCP লিজৰ আবেদন কৰা হয়, পেছ-প্ৰক্ৰিয়াত লিজৰ মেয়াদত পুনৰ-সংযোজন কৰা হয় আৰু বিনাশকালত মুক্ত কৰা হয়। প্ৰতিটো অনুৰোধৰ সৈতে চটি টাইম-আউট থাকে; গেটওয়ে নথাকিলে বা CI পৰিৱেশত সূচনা বাধাগ্ৰস্ত নহয়।

### সংযোগ, পুনৰ্ব্যৱহাৰ আৰু পৰিভ্ৰমণ

- `boot_client_p2p` / `boot_server_p2p`: একেখন ছেশনৰ পইণ্ট-টু-পইণ্ট দ্বি-স্তৰ সংযোগ আৰু পশ্চাদ্ভূমি প্ৰহাৰৰ গৰম সংমিশ্ৰণ।
- `boot_mux_client` / `mux_daemon_spray`: সহ-গাৰ্ডিয়ান পৰত বহু-ছেশন লুকানো সংযোগ, প্ৰতিসমমীট NAT সমন্বিত স্প্ৰেই আৰু TCP একেলৈ খোলা (`obfs_tcp_sim_open`)।
- `roam_obfs_udp`: নেটৱৰ্ক সলনি কৰাৰ পিছত নতুন UDP পৰতে অনুসন্ধান কৰি বৰ্তমান বহু-পথ ছেশন স্থানান্তৰণ কৰা হয়।
