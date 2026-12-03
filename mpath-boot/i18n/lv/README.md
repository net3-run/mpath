# Dubultsteka caurdūšana un daudzceļu startēšana

`mpath-boot` atdala daudzceļu lietojumprogrammu savienojumu izveides plūsmu kā neatkarīgu starta slāni: STUN atspīlējums, sabiedrisko un pārklājuma/lokālo tīklu četru kanalu paralēla caurdūšana, UDP sacīkne, vienlaicīga TCP atvēršana un portu maiņas pārejošana tīkla zuduma gadījumā; kopīgs [msync](https://atomgit.com/net3/mpath/tree/main/msync) un [bbb](https://atomgit.com/net3/mpath/tree/main/bbb) lietojumam.

Pamatslānī tiek izmantoti [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip), [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) un [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs).

Klients izmanto paralēlu atkāpšanos pēc RFC 8305: 200 ms pēc UDP caurdūšanas starta vienlaikus tiek mēģināti visi TCP kandidāti, uzvar ātrākais; ja UDP tiek bloķēts, netiek gaidīts pilns caurdūšanas logs. Kandidātu profils vispirms skenē lokālās saskarnes, un, ja nav sabiedrīga vai ULA IPv6, pāriet v6 STUN.

## Lietošana un saskarnes

```rust
//! Demonstrē kopīga porta skata, dubultsteka kandidātu profila un skaidra teksta/sakļūtu nesēju izveidi.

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
    // Savāc kopīgos četru sliežu UDP portus un TCP klausīšanās portus
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // Izveido caurdūšanas kandidātu profilu pret otrs puses redzamo IP un izsaka UDP/TCP adreses sarakstu
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // Bezkonfigurācijas skaidra teksta vai sakļūtu nesēji tālākai savienojumu izveidei
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### Pārlīces nesēji

- `PlainCarrier`: tieša `HioLink` skaidra teksta UDP/TCP pārlīce.
- `ObfsCarrier`: katram UDP/TCP apakšceļam tiek pielietots `ObfsLink`, pielāgots kopīgā porta atšķirošanai.
- `AeadCarrier`: virziena AES-256-GCM nesējs; divu atslēgu paplašināšana tiek veikta tikai vienu reizi un ar `Rc` koplietota visiem caurdūšanas ligzdveidniem.

### Portu pulks un kandidātu profils

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: saista sabiedriskā un pārklājuma tīkla v4/v6 paralēlos kanalus un veic STUN atspīlējumu.
- `SharedBootPool`: kešoj demona STUN kartojumu, lokālās tīkla saskarnes skatu un klausīšanās portus; `fetch_refresh` / `apply_refresh` atbalsta bezslēgas fona pakāpenisku atjaunošanu.
- Vientaurē portu kartojums: startā tiek pētīts noklusējuma vientaurētājs, pēc RFC 6886 NAT-PMP / RFC 6887 PCP tiek pieprasīti UDP/TCP nomas, fonā atjaunotas pēc nomas termiņa un izlaužoties atbrīvotas. Katrs pieprasījums ar īsu laika limitu; bez vientaurētāja vai CI vidē startēšana netiek bloķēta.

### Savienojumu izveide, koplietošana un pārejošana

- `boot_client_p2p` / `boot_server_p2p`: vienas sesijas punkts-punktam dubultsteka savienojumu izveide un fona caurdūšanas karsto apvienošana.
- `boot_mux_client` / `mux_daemon_spray`: daudzu sesiju sakļūtu savienojumu izveide kopīgajā demona portā, simetriskā NAT saskaņota izsmidzināšana un vienlaicīga TCP atvēršana (`obfs_tcp_sim_open`).
- `roam_obfs_udp`: pēc tīkla pārslēgšanas ar jaunu UDP portu tiek veikta izpēte un esošās daudzceļu sesijas migrācija.
