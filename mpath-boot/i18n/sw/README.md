# Ufuliaji wa Tufe-Mbili na Utawanyishaji wa Njia-Nyingi

`mpath-boot` hutoa tabaka la utawanyishaji laulijitegemea kwa utaratibu wa kujenga uhusiano wa matumizi ya njia-nyingi: uakisi wa STUN, ufuliaji wa njia nne kwa wakati mtandaoni ya umma na mtandao wa kufunika/ndani, ushindani wa UDP, uvumbuzi wa pamoja wa TCP na uhamaji wa mstari mwingine wakati wa kupoteza mtandao, yote yakigawiwa na [msync](https://atomgit.com/net3/mpath/tree/main/msync) na [bbb](https://atomgit.com/net3/mpath/tree/main/bbb).

Chapa cha chini hutumia [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip), [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) na [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs).

Mteja anafuata mrejeshaji wa wakati wa RFC 8305: baada ya ufuliaji wa UDP kuanza, baada ya ms 200 anaita wanachaguliwa wote wa TCP kwa wakati huo, mwenye kufanikia kwanza anashinda, na ukiwa na UDP imeshikiliwa haikutani muda wa ufuliaji kamili. Wiano wa wanachaguliwa huchambua vifaa vya ndani kwanza, ukiona hakuna mtandao wa umma au ULA IPv6, v6 STUN huachwa.

## Matumizi na Vichwa

```rust
//! Inaonyesha jinsi ya kujenga mwonekano wa mistari iliyoshirikiwa, wiano wa wanachaguliwa wa tufe-mbili na kibebeshi cha wazi/mwinganyiko.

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
    // Kujumlisha mistari ya UDP ya njia nne iliyoshirikiwa na mstari wa kusikiliza wa TCP
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // Kujenga wiano wa wanachaguliwa wa ufuliaji dhidi ya IP inayoonekana upande mwingine, na kutoa orodha ya anwani za UDP/TCP
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // Kibebeshi cha wazi au mwinganyiko bila usambazaji, kinachoweza kuchaguliwa kwa uhusiano wa baadaye
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### Vibebeishi vya Usafirishaji

- `PlainCarrier`: Usafirishaji wa wazi wa UDP/TCP unaotumia `HioLink` moja kwa moja.
- `ObfsCarrier`: Kila njia ndogo ya UDP/TCP hupakwa na `ObfsLink`, kinachoendana na kutenganisha mistari iliyoshirikiwa.
- `AeadCarrier`: Kibebeshi cha AES-256-GCM chenye mwelekeo, usambazaji wa fungu mbili hupanuka mara moja tu na kugawanywa na `Rc` kwenye soketi zote za ufuliaji.

### Puli ya Mistari na Wiano wa Wanachaguliwa

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: Kufunga njia za v4/v6 za mtandao wa umma na mtandao wa kufunika kwa wakati, na kumaliza uakisi wa STUN.
- `SharedBootPool`: Huhifadhi kumbukumbu ya ulinganifu wa STUN wa programu ya kumlinya, mwonekano wa kadi ya mtandao ndani na mistari ya kusikiliza; `fetch_refresh` / `apply_refresh` hutii uwezo wa kusanza usawa isiokandamizwa nyuma ya mkakati.
- Ulinganifu wa mistari ya mlango: kumalizia kuanza, huchunguza mlango chanzikiwa; hufanya maombi ya uwahibiti wa UDP/TCP kulingana na RFC 6886 NAT-PMP / RFC 6887 PCP; nyuma ya mkakati husanisha usawa kulingana na mwako na kutupwa wakati wa kuondokana. Kila maombi lina muda mfupi wa kukamilika; mlango usiokuliko au mazingira ya CI haziui utawanyishaji.

### Kuunda Uhusiano, Kutumia Tena na Kuhamia

- `boot_client_p2p` / `boot_server_p2p`: Kuunda uhusiano wa tufe-mbili wa mteja-mpakani kwa kiungo kimoja na ufuliaji nyuma ya mkakati wa kuwasiliana.
- `boot_mux_client` / `mux_daemon_spray`: Kuunda uhusiano wa mwinganyiko kwa viungo vingi kwenye mistari ya kumlinya iliyoshirikiwa, upapishaji unaokaribiana wa NAT yenye ulinganifu na uvumbuzi wa pamoja wa TCP (`obfs_tcp_sim_open`).
- `roam_obfs_udp`: Baada ya kubadilisha mtandao, huchunguza kwa mstari mpya wa UDP na kusogeza viungo vilivyopo vya njia-nyingi.
