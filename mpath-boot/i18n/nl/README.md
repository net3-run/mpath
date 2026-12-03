# Dual-stack-hole-punching en multipath-bootstrapping

`mpath-boot` abstraheert de verbindingsopbouw van multipath-applicaties naar een aparte bootstrap-laag: STUN-reflectie, gelijktijdige hole-punching via vier kanalen (publiek netwerk en overlaynetwerk/intranet), UDP-racing, TCP simultaneous open en roaming bij netwerkverlies met poortwissel; dit wordt gedeeld door [msync](https://atomgit.com/net3/mpath/tree/main/msync) en [bbb](https://atomgit.com/net3/mpath/tree/main/bbb).

Onderliggend wordt gebruikgemaakt van [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip), [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) en [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs).

De client voert volgens RFC 8305 gelijktijdige fallback uit: 200 ms na de start van UDP-hole-punching worden alle TCP-kandidaten tegelijkertijd gediald; de eerste die slaagt, wint. Als UDP geblokkeerd is, wordt niet het volledige hole-punchingvenster afgewacht. Het kandidatenprofiel scant eerst de lokale interfaces en slaat v6 STUN over wanneer er geen publiek of ULA IPv6-adres is.

## Gebruik en interfaces

```rust
//! Demonstreert het construeren van een gedeelde poortweergave, dual-stack-kandidaatprofielen en plaintext-/obfs-carriers.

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
    // Verzamelt de gedeelde vierbaans UDP-poorten en TCP-luisterpoorten.
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // Bouwt een hole-punching-kandidaatprofiel op basis van het voor de peer zichtbare IP en extraheert de UDP/TCP-adressenlijst.
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // Zero-config plaintext- of obfs-carrier voor latere selectie bij verbindingsopbouw.
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### Transportcarriers

- `PlainCarrier`: gebruikt rechtstreeks de plaintext UDP/TCP-transport van `HioLink`.
- `ObfsCarrier`: past `ObfsLink` toe op elk UDP/TCP-subpad, afgestemd op demultiplexing van gedeelde poorten.
- `AeadCarrier`: directionele AES-256-GCM-carrier; de twee sleutelschema's worden slechts één keer uitgebreid en via `Rc` gedeeld met alle hole-punching-sockets.

### Poortpool en kandidaatprofielen

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: bindt gelijktijdige v4/v6-kanalen voor publiek netwerk en overlaynetwerk en rondt STUN-reflectie af.
- `SharedBootPool`: cachet de STUN-mapping, de lokale weergave van netwerkinterfaces en de luisterpoorten van het daemonproces; `fetch_refresh` / `apply_refresh` ondersteunen lockvrije incrementele achtergrondverversing.
- Gateway-poortmapping: detecteert bij het opstarten onmiddellijk de standaardgateway, vraagt UDP/TCP-leases aan volgens RFC 6886 NAT-PMP / RFC 6887 PCP, verlengt deze op de achtergrond op basis van de leaseperiode en geeft ze vrij bij destructie. Elke aanvraag heeft een korte timeout; zonder gateway of in een CI-omgeving wordt de bootstrap niet geblokkeerd.

### Verbindingsopbouw, hergebruik en roaming

- `boot_client_p2p` / `boot_server_p2p`: single-session point-to-point dual-stack-verbindingsopbouw en hot-aggregatie van hole-punching op de achtergrond.
- `boot_mux_client` / `mux_daemon_spray`: obfuscated multi-session-verbindingsopbouw op de gedeelde daemonpoort, coöperatieve spraying bij symmetrische NAT en TCP simultaneous open (`obfs_tcp_sim_open`).
- `roam_obfs_udp`: detecteert en migreert bestaande multipath-sessies na een netwerkwissel met een nieuwe UDP-poort.
