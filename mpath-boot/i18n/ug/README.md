# قوش ستېك دېلەك ئېچىش ۋە كۆپ يوللۇق يېتەكلەش

`mpath-boot` كۆپ يوللۇق ئەپلەرنىڭ ئالاقە قۇرۇش جەريانىنى ئائىرى بىر يېتەكلەش قاتلامى سۈپىتىدە ئايرىلىدۇ: STUN قايتۇرۇش، ئامماق ۋە قاپلاش تور/ئىچكى تورنىڭ تۆrt ئارنىمدىكى پاراللېل دېلەك ئېچىش، UDP yarash، TCP بىر ۋاقىتتا ئېچىش ھەم تور بۇزۇلغاندا پورت ئالماشتۇرۇپ يۆلۈنۈش، [msync](https://atomgit.com/net3/mpath/tree/main/msync) ۋە [bbb](https://atomgit.com/net3/mpath/tree/main/bbb) ئۈچۈن ئورتاق ئىشلىتىلىدۇ.

ئاستى قەۋەت [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)، [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip)، [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) ۋە [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) نى ئىشلىتىدۇ.

مۇلازىمەتچى RFC 8305 بويىچە پاراللېل كېرى قايتىدۇ: UDP دېلەك ئېچىش باشلىنىپ 200 ms ئۆتكەندىن كېيىن بارلىق TCP نامزاتلارغا ئوخشاش ۋاقىتتا نۇمۇرلايدۇ، بىرىنچى مۇۋەپپەقىيەتلىك بولغانى يېنىلىدۇ، UDP توسۇلغاندا پۈتۈن دېلەك ئېچىش ۋاقتىنى كۈتمەيدۇ. نامزات پىلانى ئالدى بىلەن ماسىنىلىق ئارنىملارنى تەكشۈرىدۇ، ئامماق ياكى ULA IPv6 بولمىسا v6 STUN نى ئۆتىۋەتىدۇ.

## ئىشلىتىش ۋە ئارلىق

```rust
//! ئورتاق پورت كۆرۈنمىسى، قوش ستېك نامزات پىلانى ھەم ئېچىق/خىلاپ كۆتۈرگۈچى قۇرۇشنى كۆرسىتىدۇ.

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
    // ئورتاق ئىشلىتىلىدىغان تۆrt سىزىق UDP پورتلىرى ۋە TCP كونىتسېپتور پورتلىرىنى جەمئلەيدۇ
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // قارشى تەرەپكە كۆرۈنىدىغان IP غا ئاساسەن دېلەك ئېچىش نامزات پىلانى قۇرۇلىدۇ، UDP/TCP ئادرېس تىزىملىكى چىقىرىلىدۇ
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // كېيىنكى ئالاقە قۇرۇشتا تاللاش ئۈچۈن نۆل تەڭشەك ئېچىق ياكى خىلاپ كۆتۈرگۈچى
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### يەتكۈزۈش كۆتۈرگۈچى

- `PlainCarrier`: `HioLink` نىڭ ئېچىق UDP/TCP يەتكۈزۈشىنى بىۋاسىتە ئىشلىتىدۇ.
- `ObfsCarrier`: ھەر بىر UDP/TCP يول تارماقىغا `ObfsLink` نى تاقلايدۇ، ئورتاق پورت ئايرىپ بۆلۈشكە ماسلىشىدۇ.
- `AeadCarrier`: يۆنىلىشلىك AES-256-GCM كۆتۈرگۈچى، ئىككى تۈر كۇچۇر تەڭشەش پىلانى پەقەت بىر قېتىم كېڭەيتىلىدۇ ۋە `Rc` ئارقىلىق بارلىق دېلەك ئېچىش سوكېتلارىغا ئورتاقلىشىلىدۇ.

### پورت پولى ۋە نامزات پىلانى

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: ئامماق ۋە قاپلاش تورنىڭ v4/v6 پاراللېل ئارنىملىرىنى باغلايدۇ، STUN قايتۇرۇشنى تاماملايدۇ.
- `SharedBootPool`: ھەربۇتچى پروسسنىڭ STUN سىزىلما، ئۆز يۆنىلىشلىك تور كارتا كۆرۈنمىسى ۋە كونىتسېپتور پورتلىرىنى كەشكە ساقلايدۇ؛ `fetch_refresh` / `apply_refresh` قۇلۇپسىز تەتۈر تراكېرلىق يېڭىلىنىشنى قوللايدۇ.
- گېيتۋېك پورت سىزىلما: قوزغىلىش ۋاقتىدا كۆرسەتمە گېيتۋېكنى تەكشۈرىدۇ، RFC 6886 NAT-PMP / RFC 6887 PCP بويىچە UDP/TCP ئىجارە كېڭەكمۇرىسىنى سۇرايدۇ، تەتۈردە ئىجارە مۇددىتى بويىچە يېڭىلايدۇ ۋە يوقىتىلغاندا بوشىتىدۇ. ھەر بىر ئىبارا قىسىق ۋاقىت ۋاقلانمىسى بار، گېيتۋېك بولمىسا ياكى CI مۇھىتىدا يېتەكلەشنى توكسىتىۋەتمەيدۇ.

### ئالاقە قۇرۇش، قايتا ئىشلىتىش ۋە يۆلۈنۈش

- `boot_client_p2p` / `boot_server_p2p`: بىر سېسسىيەلىك ئۇچ-ئۇچ قوش ستېك ئالاقە قۇرۇش ۋە تەتۈر دېلەك ئېچىش قىزىق بىرلەشتۈرۈش.
- `boot_mux_client` / `mux_daemon_spray`: ئورتاق ھەربۇتچى پورتىدىكى كۆپ سېسسىيە خىلاپ ئالاقە قۇرۇش، سىممېترىك NAT بىرلەشتۈرۈلگەن پۈركۈش ۋە TCP بىر ۋاقىتتا ئېچىش (`obfs_tcp_sim_open`).
- `roam_obfs_udp`: تور ئالماشتۇرۇلغاندىن كېيىن يېڭى UDP پورتى بىلەن تەكشۈرۈپ ھازىرقى كۆپ يوللۇق سېسسىيەنى يۆتكەيدۇ.
