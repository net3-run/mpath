# Briseadh Pont Dhá-staice agus Crosbhádú Iolbhealaigh

Struchtúrann `mpath-boot` an chomhlacht nasc iolbhealach mar shraith chrosbhádaithe neamhspleách: frithchaitheamh STUN, briseadh pont ceithre-chanáil comhthreomhar ar an eangar coitiúil agus ar an eangar scáth/inmharthan, last UDP, oscailt chomhlíonra TCP, agus tuarie athrú port ar dhí-cheangal, in rogha ag [msync](https://atomgit.com/net3/mpath/tree/main/msync) agus [bbb](https://atomgit.com/net3/mpath/tree/main/bbb).

Sa bhunábhar, úsáidtear [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip), [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) agus [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs).

Leanann an t-áitiúir tarrtháil chomhthreomhar de réir RFC 8305: tosaíonn briseadh pont UDP, agus tar éis 200 ms díorthaítear gach tionscharn TCP isteach ag an am céanna — buaíonn an ceann is fearr ar dtús, agus nuair a bhíonn UDP blocáilte, ní fanann sé an fuinneog phointe iomlán. Scanáiltear na hidirlíní áitiúla ar dtús chun próifíl tionscharnaí a dhéanamh, agus nuair nach bhfuil IPv6 coitiúil ná ULA ann, scaoiltear STUN v6.

## Úsáid agus Idirlín

```rust
//! Taispeánta: tógáil radharc port comhroinnte, próifíl tionscharnaí dhá-staice, agus iompróir ceadplána/doiléir.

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
    // Cruinnigh na poirt UDP ceithre-réic chomhroinnte agus na poirt éisteacha TCP
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // Tóg próifíl tionscharnaí bristeán pont le haghaidh IP infheicthe an phair, agus tarrucaigh liosta seoladha UDP/TCP
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // Iompróir ceadplána nó doiléir glan-chumraithe do roghnú bunaithe nasc ina ndia
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### Iompróirí Iompair

- `PlainCarrier`: iompar ceadplána UDP/TCP trí `HioLink` go díreach.
- `ObfsCarrier`: cuirtear `ObfsLink` i bhfeidhm ar gach forbhhealach UDP/TCP, oiriúnaithe do dhí-iolrú port comhroinnte.
- `AeadCarrier`: iompróir AES-256-GCM treocheannach, le dhá shraith eochrach a leathnaítear amháin agus a roinntear ar gach soicéad bristeán trí `Rc`.

### Pobail Port agus Próifíl Tionscharnaí

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: ceanglaíonn na canáilí comhthreomhara v4/v6 don eangar coitiúil agus don eangar scáth, agus críochnaítear an frithchaitheamh STUN.
- `SharedBootPool`: taisc leictreach ar mhaidliú STUN an diúin, radharc NIC áitiúil agus poirt éisteacha; tacaíonn `fetch_refresh` / `apply_refresh` le hathnuachán méadrach cúlra saor ó shlabhra.
- Léarscáil port an gheáit: tascófar an luí réamhshocraithe ar dheisiú, iarrtar ábharraí UDP/TCP de réir RFC 6886 NAT-PMP / RFC 6887 PCP, athnuaíonn sé sa chúlra de réir tréimhse ábhair agus scaoilear ag an dhíscaoileacht. Tá amú gairid ar gheis, agus ní bhlóicfidh an crosbhádú gan luí nó i gcomhshaol CI.

### Bunú Nasc, Athúsáid agus Tuarie

- `boot_client_p2p` / `boot_server_p2p`: nasc pointe-go-phointe dhá-staice aon-chomhairle agus cuimhriú teata bristeán cúlra.
- `boot_mux_client` / `mux_daemon_spray`: bunú nasc doiléir iol-chomhairle ar phort diúin comhroinnte, scaipéad comhsholúil NAT siméadrach agus oscailt chomhlíonra TCP (`obfs_tcp_sim_open`).
- `roam_obfs_udp`: scrúdaíonn port UDP nua agus aistríonn seirbhís iolbhealach atá ann tar éis athrú eangar.
