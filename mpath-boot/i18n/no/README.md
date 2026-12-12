# Dubbelstak-portpunching og multipath-bootstrap

`mpath-boot` utskiller multipath-apps tilkoblingsprosess i et uavhengig bootstrap-lag: STUN-refleks, firekanals portpunching i parallell over offentligt nett og overlay/innernett, UDP-racing, TCP-samtidig åpning og portroaming ved nettverksendring – felles for [msync](https://atomgit.com/net3/mpath/tree/main/msync) og [bbb](https://atomgit.com/net3/mpath/tree/main/bbb).

Underlaget bruker [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip), [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) og [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs).

Klienten bruker konverterende fallover i henhold til RFC 8305: etter 200 ms fra UDP-portpunch-start dialeres alle TCP-kandidater samtidig; den som lykkes først vinner, og når UDP er blokkert ventes det ikke ut hele punch-vinduet. Kandidatprofilen skanner først lokale grensesnitt; mangler offentlig eller ULA IPv6, hoppes v6 STUN over.

## Bruk og grensesnitt

```rust
//! ! Demonstrerer konstruksjon av delt portvisning, dubbelstak-kandidatprofil og klartekst/kamouflasjebærere.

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
    // Samler de delte firebaner-UDP-portene og TCP-lytteportene
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // Bygger portpunch-kandidatprofil mot motpartens synlige IP og trekker ut UDP/TCP-adresselister
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // Konfigurasjonsfrie klartekst- eller kamouflasjebærere for senere tilkoblingsvalg
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### Transportbærere

- `PlainCarrier`: Direkte klartekst UDP/TCP-transport via `HioLink`.
- `ObfsCarrier`: Bruker `ObfsLink` for hver UDP/TCP-understi, tilpasset demultiplexering på delte porter.
- `AeadCarrier`: Retningsbestemt AES-256-GCM-bærer; to nøkkeldrivninger utvides kun én gang og deles via `Rc` til alle portpunch-socketer.

### Portpulje og kandidatprofiler

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: Binder parallelle v4/v6-kanaler over offentligt nett og overlay-nett, og fullfører STUN-refleks.
- `SharedBootPool`: Misker STUN-mappinger, lokal NIC-visning og lytteports fra daemon-prosessen; `fetch_refresh` / `apply_refresh` støtter låsfrie bakgrunnsoppdateringer med inkrementelt fornying.
- Gateways portmapping: Detekterer standardgateway ved oppstart, ber om UDP/TCP-leaser i henhold til RFC 6886 NAT-PMP / RFC 6887 PCP, fornyes i bakgrunn etter leasetid og frigis ved destruksjon. Hver forespørsel har kort tidsfrist; manglende gateway eller CI-miljø blokkerer ikke bootstrapping.

### Tilkobling, gjenbruk og roaming

- `boot_client_p2p` / `boot_server_p2p`: Peer-to-peer dubbelstak-tilkobling for enkeltsesjon med bakgrunnsportpunching og het konvergens.
- `boot_mux_client` / `mux_daemon_spray`: Flersesjons kamouflert tilkobling på delt daemon-port, koordinert spraying ved symmetrisk NAT og TCP-samtidig åpning (`obfs_tcp_sim_open`).
- `roam_obfs_udp`: Etter nettverkskval detekteres ny UDP-port og eksisterende multipath-sesjoner migreres.
