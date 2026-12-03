# Tyllu pentyr deuol a chychwyn lluosllwybr

Mae `mpath-boot` yn creu haen gychwyn annibynnol ar gyfer y broses o sefydlu cysylltiadau mewn cymwysiadau lluosllwybr: adlewyrchiad STUN, tyllu cydamserol ar bedair sianel ar y rhwydwaith cyhoeddus a'r rhwydwaith gorchudd/mewnol, rasio UDP, agor TCP ar yr un pryd, a chrwydrо i borthladd newydd ar ôl colli cysylltiad â'r rhwydwaith, i'w defnyddio ar y cyd gan [msync](https://atomgit.com/net3/mpath/tree/main/msync) a [bbb](https://atomgit.com/net3/mpath/tree/main/bbb).

Ar y gwaelod, mae'n defnyddio [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip), [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) a [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs).

Mae'r cleient yn defnyddio cwympiad cydamserol yn ôl RFC 8305: 200 ms ar ôl i dyllu UDP ddechrau, mae'n deialu pob ymgeisydd TCP ar yr un pryd, ac mae'r cyntaf i lwyddo yn ennill; pan rwystrrir UDP, nid yw bellach yn aros tan ddiwedd y ffenestr dyllu gyfan. Mae'r proffil ymgeiswyr yn sganio rhyngwynebau'r peiriant lleol yn gyntaf, ac yn hepgor STUN v6 os nad oes cyfeiriad IPv6 cyhoeddus nac ULA ar gael.

## Defnydd a rhyngwynebau

```rust
//! Yn dangos sut i lunio golwg o borthladdoedd a rennir, proffil ymgeiswyr pentyr deuol, a chludwyr testun plaen/aneglur.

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
    // Yn cynnull y porthladdoedd UDP pedair lôn a'r porthladd gwrando TCP sy'n cael eu defnyddio ar y cyd
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // Yn adeiladu proffil ymgeiswyr tyllu ar gyfer cyfeiriadau IP sy'n weladwy i'r cyfoedion, ac yn echdynnu rhestrau cyfeiriadau UDP/TCP
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // Cludwyr testun plaen neu aneglur heb ffurfweddiad, i'w dewis ar gyfer sefydlu cysylltiadau'n nes ymlaen
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### Cludwyr trawsyrru

- `PlainCarrier`: Yn defnyddio trawsyrru UDP/TCP testun plaen `HioLink` yn uniongyrchol.
- `ObfsCarrier`: Yn cymhwyso `ObfsLink` i bob isllwybr UDP/TCP, gan addasu at dadamlblexio porthladd a rennir.
- `AeadCarrier`: Cludwr cyfeiriadol AES-256-GCM, lle mae dwy amserlen allweddi ond yn cael eu hestyn unwaith, ac mae `Rc` yn eu rhannu â'r holl socedi tyllu.

### Pwll porthladdoedd a phroffil ymgeiswyr

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: Yn rhwymo sianeli cydamserol v4/v6 ar y rhwydwaith cyhoeddus a'r rhwydwaith gorchudd, ac yn cwblhau adlewyrchiad STUN.
- `SharedBootPool`: Yn cadw mapiadau STUN y daemon, golwg o'r cardiau rhwydwaith lleol, a phorthladdoedd gwrando yn y storfa; mae `fetch_refresh` / `apply_refresh` yn cefnogi adnewyddu cynyddol heb gloeon yn y cefndir.
- Mapio porthladdoedd y porth: Wrth gychwyn, mae'n archwilio'r porth rhagosodedig ar unwaith, yn gwneud cais am brydlesau UDP/TCP yn ôl RFC 6886 NAT-PMP / RFC 6887 PCP, yn eu hadnewyddu yn y cefndir yn ôl cyfnod y brydles ac yn eu rhyddhau wrth ddinistrio. Mae gan bob cais derfyn amser byr. Ni fydd y broses gychwyn yn cael ei blocio os nad oes porth neu mewn amgylchedd CI.

### Sefydlu cysylltiadau, amlblexio a chrwydrо

- `boot_client_p2p` / `boot_server_p2p`: Sefydlu cysylltiad pentyr deuol cyfoed-i-gyfoed un sesiwn a chydgyfeirio tyllu cynnes yn y cefndir.
- `boot_mux_client` / `mux_daemon_spray`: Sefydlu cysylltiadau aneglur aml-sesiwn ar borthladd daemon a rennir, chwistrellu cydgysylltiedig ar gyfer NAT cymesur, ac agor TCP ar yr un pryd (`obfs_tcp_sim_open`).
- `roam_obfs_udp`: Ar ôl newid rhwydwaith, mae'n archwilio â phorthladd UDP newydd ac yn mudo'r sesiwn lluosllwybr bresennol.
