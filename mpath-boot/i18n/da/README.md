# Dual-stack-hole-punching og multipath-bootstrap

`mpath-boot` udtrækker forbindelsesetableringsprocessen for multipath-applikationer til et selvstændigt bootstrap-lag, som deles af [msync](https://atomgit.com/net3/mpath/tree/main/msync) og [bbb](https://atomgit.com/net3/mpath/tree/main/bbb): STUN-refleksion, samtidig hole punching over fire kanaler på det offentlige net samt overlay-/interne netværk, UDP-kapløb, simultan TCP-åbning samt roaming med portskift ved netværkstab.

Det underliggende lag anvender [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip), [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) og [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs).

Klienten udfører samtidig fallback i henhold til RFC 8305: 200 ms efter starten af UDP-hole punching oprettes der samtidig forbindelse til alle TCP-kandidater, og den første, der lykkes, vinder. Hvis UDP er blokeret, venter den ikke længere på, at hele hole punching-vinduet udløber. Kandidatprofilen scanner først de lokale interfaces og springer v6 STUN over, hvis der ikke findes en offentlig eller ULA-baseret IPv6-adresse.

## Anvendelse og grænseflader

```rust
//! Demonstrerer opbygning af en delt portvisning, en dual-stack-kandidatprofil samt klartekst-/sløringsbærere.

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
    // Samler de fælles UDP-porte til fire spor samt TCP-lytteporten
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // Opbygger en kandidatprofil til hole punching på baggrund af den IP-adresse, som modparten kan se, og udtrækker UDP-/TCP-adresselister
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // Klartekst- eller sløringsbærere med nulkonfiguration til valg ved senere forbindelsesetablering
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### Transportbærere

- `PlainCarrier`: Bruger direkte `HioLink`s UDP/TCP-transport i klartekst.
- `ObfsCarrier`: Anvender `ObfsLink` på hver UDP/TCP-understi og understøtter demultiplexering på delte porte.
- `AeadCarrier`: Retningsafhængig AES-256-GCM-bærer; de to nøgleplaner udvides kun én gang og deles via `Rc` med alle sockets til hole punching.

### Portpuljer og kandidatprofiler

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: Binder samtidige v4/v6-kanaler på det offentlige net og overlay-nettet og udfører STUN-refleksion.
- `SharedBootPool`: Cacher dæmonens STUN-mappinger, oversigten over lokale netværkskort og lytteporte; `fetch_refresh` / `apply_refresh` understøtter låsefri, trinvis opdatering i baggrunden.
- Gateway-portmapping: Standardgatewayen registreres ved opstart, og der anmodes om UDP/TCP-leases i henhold til RFC 6886 NAT-PMP / RFC 6887 PCP. Leasene fornys i baggrunden efter leaseperioden og frigives ved destruktion. Hver anmodning har en kort timeout, så en manglende gateway eller et CI-miljø ikke blokerer bootstrap.

### Forbindelsesetablering, multipleksning og roaming

- `boot_client_p2p` / `boot_server_p2p`: Dual-stack-etablering af en enkelt peer-to-peer-session samt varm konvergens af hole punching i baggrunden.
- `boot_mux_client` / `mux_daemon_spray`: Sløret etablering af flere sessioner på en fælles dæmonport, koordineret spray ved symmetrisk NAT og simultan TCP-åbning (`obfs_tcp_sim_open`).
- `roam_obfs_udp`: Sonderer via en ny UDP-port efter et netværksskift og migrerer eksisterende multipath-sessioner.
