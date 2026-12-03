# ද්විත්‍ර-ස්ටැක් හෝල්-පන්චිං සහ බහු-පථ මාර්ගදර්ශනය

`mpath-boot` යනු බහු-පථ යෙදුම්වල සම්බන්ධතා ගොඩනැගුම් ප්‍රකාශනය තනි මාර්ගදර්ශන ස්ථරයක් ලෙස ඉවත් කරයි: STUN ප්‍රතිබිම්බනය, මහජන ජාලය සහ ආවරණ/අභ්‍යන්තර ජාලවල සිවු-පංති ගණ්ඩානු හෝල්-පන්චිං, UDP තර්භා, TCP එකවර විවෘත කිරීම සහ ජාල විඳීමෙන් වර්තන මාරු ගමන්, මෙය [msync](https://atomgit.com/net3/mpath/tree/main/msync) සහ [bbb](https://atomgit.com/net3/mpath/tree/main/bbb) දෙකටම පොදුවේ සේවය කරයි.

පහළ දර්ශනය [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip), [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) සහ [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) භාවිතා කරයි.

ගිණුම්කරු RFC 8305 අනුව ගණ්ඩානු ආපසු හැරවුම භාවිතා කරයි: UDP හෝල්-පන්චිං ආරම්භයෙන් 200 ms පසුව TCP අභිරුචි සියල්ල එකවර අමතයි, පළමුව සාර්ථක වූ අය ජය ගනී, UDP අවහිර වූ විට මුළු හෝල්-පන්චිං කාලයම රැක සිට නොමැත. අභිරුචි පින්දුව ආරම්භයේදී මේකින් අන්තර්ගතයක් ස්කන්තනය කරයි, මහජන ජාලයක් හෝ ULA IPv6 නොමැති විට v6 STUN පනිවිල් කරයි.

## භාවිතය සහ අන්තර්මුහුර්ත

```rust
/// බෙදාගත් වර්තන දසුන, ද්විත්‍ර-ස්ටැක් අභිරුචි පින්දුව සහ සූදා/කූටනි කාය ගොඩනැගීම පෙන්වයි.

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
    // පොදු සිවු-පථ UDP වර්තන සහ TCP ශ්‍රවණ වර්තන එකට එකතු කිරීම
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // ප්‍රතිවාදී දසුන IP එකට හෝල්-පන්චිං අභිරුචි පින්දුව ගොඩනැගීම සහ UDP/TCP ලක්ෂ්‍ය යටත්වෘත්තය ලබා ගැනීම
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // පසුකාලීන සම්බන්ධතා තෝරාගැනීම සඳහා සකසුමක් නොමැති සූදා හෝ කූටනි කාය
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### ප්‍රවාහන කාය

- `PlainCarrier`: `HioLink` හි සූදා UDP/TCP ප්‍රවාහනය සෘජුව භාවිතා කරයි.
- `ObfsCarrier`: UDP/TCP ධාරීය පථය ට්ට `ObfsLink` යොදයි, බෙදාගත් වර්තන විසර්ජනය අනුකූල කරයි.
- `AeadCarrier`: දිශානුක්ෂත AES-256-GCM කාය, යුගල යතුර පද්ධතිය දෙවරක් ප්‍රසාරණය කර `Rc` හරහා හෝල්-පන්චිං සොකට් සියල්ලට බෙදා ගනී.

### වර්තන පොල් සහ අභිරුචි පින්දුව

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: මහජන සහ ආවරණ ජාලවල v4/v6 ගණ්ඩානු පථ බන්ධනය කර STUN ප්‍රතිබිම්බනය සම්පූර්ණ කරයි.
- `SharedBootPool`: ආරක්ෂක මාර්ගදර්ශකයේ STUN මැප්පිං, ප්‍රාදේශීය කාඩ් දසුන සහ ශ්‍රවණ වර්තන නිවේදනය කරයි; `fetch_refresh` / `apply_refresh` අලක්ෂිත පසුබිම් ආරක්ෂක යාවත්කාලීන සහය දක්වයි.
- ගේට්‍වේ වර්තන මැප්පිං: ආරම්භයේදී ඉලක්ක ගේට්‍වේ එක මිනුම් කර, RFC 6886 NAT-PMP / RFC 6887 PCP අනුව UDP/TCP ප්‍රතිශේෂ ඉල්ලීම් කරයි, පසුබිමේදී ප්‍රතිශේෂ කාලය අනුව නවත්වයි සහ විනාශ කිරීමේදී නිදහස් කරයි. ඉල්ලීම සෑමක් කෙලින්ම කෙලින්ම, ගේට්‍වේ නොමැති හෝ CI පරිසරයේදී මාර්ගදර්ශනය අවහිර නොවේ.

### සම්බන්ධතා, පුනර්භාවිතය සහ ගමන්

- `boot_client_p2p` / `boot_server_p2p`: තනි සැසිය P2P ද්විත්‍ර-ස්ටැක් සම්බන්ධතා ගොඩනැගීම සහ පසුබිමේ හෝල්-පන්චිං තාප එකතු කිරීම.
- `boot_mux_client` / `mux_daemon_spray`: බෙදාගත් ආරක්ෂක වර්තන මත බහු-සැසිය කූටනි සම්බන්ධතා, සමමිතික NAT එකට ආපසු කිරීම සහ TCP එකවර විවෘත කිරීම (`obfs_tcp_sim_open`).
- `roam_obfs_udp`: ජාල මාරු වූ පසු නව UDP වර්තනයෙන් පරීක්ෂා කර වර්තමාන බහු-පථ සැසිය ගමන් කරයි.
