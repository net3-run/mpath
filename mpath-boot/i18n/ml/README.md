# ഡ്യുവൽ-സ്റ്റാക്ക് ഹോൾ പഞ്ചിംഗും മൾട്ടി-പാത്ത് ബൂട്ട്‌സ്ട്രാപ്പിംഗും

`mpath-boot` മൾട്ടി-പാത്ത് അപ്ലിക്കേഷനുകൾിലെ കണക്ഷൻ സ്ഥാപന പ്രവർത്തനത്തെ സ്വതന്ത്ര ബൂട്ട്‌സ്ട്രാപ്പിംഗ് പാളിയായി വിഘടിപ്പിക്കുന്നു: STUN റിഫ്ലക്ഷൻ, പബ്ലിക്/ഓവർലേ/ഇൻട്രാനെറ്റ് നെറ്റ്‌വർക്കുകളിൽ നാല് ചാനലുകൾ ഒരേസമയം ഹോൾ പഞ്ചിംഗ്, UDP റേസിംഗ്, TCP സിമൂൾട്ടേനിയസ് ഓപ്പൻ, നെറ്റ്‌വർക്ക് വിച്ഛേദനത്തിൽ പോർട്ട് റോമിംഗ് — ഇവ [msync](https://atomgit.com/net3/mpath/tree/main/msync) ഉം [bbb](https://atomgit.com/net3/mpath/tree/main/bbb) ഉം പൊതുവായി ഉപയോഗിക്കുന്നു.

അടിസ്ഥാന തലത്തിൽ [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip), [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) എന്നിവയും [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) ഉം ഉപയോഗിക്കുന്നു.

ക്ലയന്റ് RFC 8305 അനുസരിച്ച് സമാന്തര ഫോൾബാക്ക് പിന്തുടരുന്നു: UDP ഹോൾ പഞ്ചിംഗ് തുടങ്ങി 200 ms പിന്നെ എല്ലാ TCP സ്ഥിരാങ്കങ്ങളും ഒരേസമയം ഡയൽ ചെയ്യുന്നു, ആദ്യം വിജയം നേടുന്നതാണ് ഉത്തമം; UDP ബ്ലോക്ക് ചെയ്യപ്പെട്ടാൽ മുഴുവൻ പഞ്ചിംഗ് വിൻഡോയും നോക്കിരിക്കുന്നില്ല. സ്ഥിരാങ്ക പ്രൊഫൈൽ ആദ്യം ലോക്കൽ ഇന്റർഫേസുകൾ സ്കാൻ ചെയ്യുന്നു, പബ്ലിക് അല്ലെങ്കിൽ ULA IPv6 ഇല്ലെങ്കിൽ v6 STUN ഒഴിവാക്കുന്നു.

## ഉപയോഗവും ഇന്റർഫേസുകളും

```rust
//! ഷെയർഡ് പോർട്ട് വ്യൂ, ഡ്യുവൽ-സ്റ്റാക്ക് സ്ഥിരാങ്ക പ്രൊഫൈൽ, പ്ലെയിൻ/ഓബ്ഫസകേറ്റഡ് കയറർ എന്നിവ നിർമ്മിക്കുന്ന വിധം കാണിക്കുന്നു.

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
    // പൊതുവായ നാല്-ലെയ്ൻ UDP പോർട്ടുകളും TCP ലിസ്റ്റൻ പോർട്ടുകളും തുക കണ്ടെത്തുന്നു
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // പീയർ-ദൃശ്യമായ IP-കളിനെ ലക്ഷ്യം വീക്ഷിച്ച് ഹോൾ പഞ്ചിംഗ് സ്ഥിരാങ്ക പ്രൊഫൈൽ നിർമ്മിക്കുകയും UDP/TCP വിലാസ പട്ടികകൾ എടുക്കുകയും ചെയ്യുന്നു
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // പിന്നീട് കണക്ഷൻ ഓപ്ഷൻ തിരഞ്ഞെടുക്കാൻ ഉപയോഗിക്കുന്ന പൂജ്ജ-കോൺഫിഗ് പ്ലെയിൻ അല്ലെങ്കിൽ ഓബ്ഫസകേറ്റഡ് കയറർ
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### ട്രാൻസ്പോർട്ട് കയററുകൾ

- `PlainCarrier`: `HioLink` ഉപയോഗിച്ച് നേരിട്ട് പ്ലെയിൻ UDP/TCP ട്രാൻസ്പോർട്ട്.
- `ObfsCarrier`: ഓരോ UDP/TCP സബ്-പാത്തിനും `ObfsLink` പ്രയോഗിക്കുന്നു, ഷെയർഡ് പോർട്ട് ഡിമൾട്ടിപ്ലക്സിംഗിന് അനുസൃതമാക്കുന്നു.
- `AeadCarrier`: ദിശാപരമായ AES-256-GCM കയറർ, രണ്ട് കീ ഷെഡ്യൂലറുകൾ ഒരു തവണ മാത്രം വിപ്ലവനം ചെയ്ത് `Rc` വഴി എല്ലാ പഞ്ചിംഗ് സോക്കറ്റുകളിലേക്കും പങ്കിടുന്നു.

### പോർട്ട് പൂളും സ്ഥിരാങ്ക പ്രൊഫൈലും

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: പബ്ലിക്കും ഓവർലേയും നെറ്റ്‌വർക്കുകളുടെ v4/v6 സമാന്തര ചാനലുകൾ ബൈൻഡ് ചെയ്ത് STUN റിഫ്ലക്ഷൻ പൂർത്തിയാക്കുന്നു.
- `SharedBootPool`: ഡേമോനിന്റെ STUN മാപ്പിംഗുകൾ, ലോക്കൽ NIC വ്യൂ, ലിസ്റ്റൻ പോർട്ടുകൾ എന്നിവ കാഷ് ചെയ്യുന്നു; `fetch_refresh` / `apply_refresh` ലോക്ക്-ഫ്രീ ബാക്ക്ഗ്രൗണ്ട് ഇൻക്രിമെന്റൽ റിഫ്രഷ് പിന്തുണയ്ക്കുന്നു.
- ഗേറ്റ്‌വേ പോർട്ട് മാപ്പിംഗ്: ബൂട്ടിംഗിൽ ഡീഫോൾട്ട് ഗേറ്റ്‌വേ പരിശോധിച്ച്, RFC 6886 NAT-PMP / RFC 6887 PCP അനുസരിച്ച് UDP/TCP ലീസുകൾ അപേക്ഷിക്കുന്നു, ബാക്ക്ഗ്രൗണ്ടിൽ ലീസ് കാലയളവിനനുസരിച്ച് നവീകരിക്കുകയും ഡിസ്റ്റ്രക്ഷനിൽ സ്വതന്ത്രമാക്കുകയും ചെയ്യുന്നു. ഓരോ അപേക്ഷയ്ക്കും ഷോർട്ട് ടൈംഔട്ട്; ഗേറ്റ്‌വേ ഇല്ലെങ്കിലോ CI പ്രതീകരണത്തിലായാലും ബൂട്ട്‌സ്ട്രാപ്പിംഗ് ബ്ലോക്ക് ചെയ്യപ്പെടില്ല.

### കണക്ഷൻ, പുനരുപയോഗവും റോമിംഗും

- `boot_client_p2p` / `boot_server_p2p`: സിംഗൽ-സെഷൻ P2P ഡ്യുവൽ-സ്റ്റാക്ക് കണക്ഷനും ബാക്ക്ഗ്രൗണ്ട് പഞ്ചിംഗ് ഹോട്ട് അഗ്രിഗേഷനും.
- `boot_mux_client` / `mux_daemon_spray`: ഷെയർഡ് ഡേമൺ പോർട്ടിലെ മൾട്ടി-സെഷൻ ഓബ്ഫസകേറ്റഡ് കണക്ഷൻ, സിമട്രിക് NAT സഹകരണ സ്പ്രേയിംഗ്, TCP സിമൂൾട്ടേനിയസ് ഓപ്പൻ (`obfs_tcp_sim_open`).
- `roam_obfs_udp`: നെറ്റ്‌വർക്ക് സ്വിച്ചിന് ശേഷം പുതിയ UDP പോർട്ട് ഉപയോഗിച്ച് പരിശോധിച്ച് നിലവിലെ മൾട്ടി-പാത്ത് സെഷൻ മിഗ്രേറ്റ് ചെയ്യുന്നു.
