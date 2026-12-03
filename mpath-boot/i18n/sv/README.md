# Dual-stack-hålslagning och multipath-bootstrap

`mpath-boot` bryter ut anslutningsflödet för multipath-applikationer till ett fristående bootstrap-lager: STUN-reflexion, samtidig hålslagning över fyra kanaler (offentliga nät samt overlay-/interna nät), UDP-racing, TCP simultaneous open samt roaming med portbyte vid nätavbrott, gemensamt för [msync](https://atomgit.com/net3/mpath/tree/main/msync) och [bbb](https://atomgit.com/net3/mpath/tree/main/bbb).

Under huven används [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip), [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) och [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs).

Klienten använder samtidig fallback enligt RFC 8305: 200 ms efter att UDP-hålslagningen har startat dialas alla TCP-kandidater samtidigt; den som lyckas först vinner, och om UDP blockeras väntar den inte ut hela hålslagningsfönstret. Kandidatprofilen skannar först de lokala gränssnitten och hoppar över v6 STUN om det inte finns offentlig IPv6 eller ULA-IPv6.

## Användning och gränssnitt

```rust
//! Demonstrerar konstruktion av en delad portvy, en dual-stack-kandidatprofil samt klartext-/obfuskeringsbärare.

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
    // Sammanställer de delade fyrspåriga UDP-portarna och TCP-lyssningsportarna.
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // Bygger en hålslagningskandidatprofil mot den IP som är synlig för motparten och extraherar UDP/TCP-adresslistan.
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // Nollkonfigurerade klartext- eller obfuskeringsbärare för val vid senare anslutningsuppbyggnad.
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### Transportbärare

- `PlainCarrier`: använder `HioLink` direkt för klartext-UDP/TCP-transport.
- `ObfsCarrier`: lägger `ObfsLink` runt varje UDP/TCP-delväg och anpassar sig till demultiplexering på delade portar.
- `AeadCarrier`: en riktad AES-256-GCM-bärare där två nyckelscheman endast expanderas en gång och delas via `Rc` till alla punch-sockets.

### Portpoolar och kandidatprofiler

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: binder samtidiga v4/v6-kanaler för offentligt nät och overlaynät och utför STUN-reflektionen.
- `SharedBootPool`: cachar daemonens STUN-mappningar, den lokala nätverkskortsvyn och lyssningsportarna; `fetch_refresh` / `apply_refresh` stöder låsfri inkrementell bakgrundsuppdatering.
- Gateway-portmappning: standardgatewayen probas vid start, UDP/TCP-lease begärs enligt RFC 6886 NAT-PMP / RFC 6887 PCP, förnyas i bakgrunden enligt leasetiden och släpps vid destruktion. Varje begäran har en kort timeout; utan gateway eller i CI-miljö blockerar det inte bootstrappingen.

### Anslutningsuppbyggnad, multiplexning och roaming

- `boot_client_p2p` / `boot_server_p2p`: punkt-till-punkt-anslutningsuppbyggnad över dual stack för en enskild session och varm aggregering av bakgrundshålslagning.
- `boot_mux_client` / `mux_daemon_spray`: obfuskerad anslutningsuppbyggnad för flera sessioner på delade daemonportar, koordinerad sprayning för symmetrisk NAT och TCP simultaneous open (`obfs_tcp_sim_open`).
- `roam_obfs_udp`: Efter nätverksbyte probar och migrerar den befintliga multipath-sessioner med en ny UDP-port.
