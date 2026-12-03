# Dual-Stack-Punching und Multipath-Bootstrapping

`mpath-boot` kapselt den Verbindungsaufbau von Multipath-Anwendungen in eine eigenständige Bootstrapping-Schicht: STUN-Reflexion, gleichzeitiges Punching über vier Kanäle (öffentliches und Overlay-/Internet), UDP-Racing, TCP-Simultaneous-Open sowie Port-Roaming bei Netzwerkausfall – gemeinsam genutzt von [msync](https://atomgit.com/net3/mpath/tree/main/msync) und [bbb](https://atomgit.com/net3/mpath/tree/main/bbb).

Auf Basis von [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip), [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) und [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs).

Der Client folgt RFC 8305 für den parallelen Fallback: 200 ms nach UDP-Punching-Start werden alle TCP-Kandidaten gleichzeitig angewählt; der erste erfolgreiche Aufbau gewinnt. Bei Blockierung von UDP wird nicht mehr die gesamte Punching-Fensterzeit abgewartet. Das Kandidatenprofil scannt zunächst die lokalen Interfaces und überspringt v6 STUN, wenn weder eine öffentliche noch eine ULA-IPv6-Adresse vorhanden ist.

## Verwendung und Schnittstellen

```rust
//! Demonstriert die Erstellung einer geteilten Port-Ansicht, eines Dual-Stack-Kandidatenprofils sowie von Klartext- bzw. Obfuskations-Carriern.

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
    // Gemeinsame vier-Kanal-UDP- und TCP-Listen-Ports aggregieren
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // Kandidatenprofil für das Punching basierend auf den für den Peer sichtbaren IPs aufbauen und UDP/TCP-Adresslisten extrahieren
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // Zero-Config-Klartext- oder Obfuskations-Carrier für die spätere Verbindungsaufbauauswahl
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### Transport-Carrier

- `PlainCarrier`: Direkte Klartext-UDP/TCP-Übertragung über `HioLink`.
- `ObfsCarrier`: Wendet für jeden UDP/TCP-Unterpfad `ObfsLink` an, angepasst an die Demultiplexung geteilter Ports.
- `AeadCarrier`: Richtungsbezogener AES-256-GCM-Carrier; beide Schlüsselpläne werden nur einmal expandiert und über `Rc` an alle Punching-Sockets weitergegeben.

### Portpools und Kandidatenprofile

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: Bindet die parallelen v4/v6-Kanäle für öffentliches und Overlay-Netz und vollzieht die STUN-Reflexion.
- `SharedBootPool`: Cached die STUN-Zuordnungen des Daemons, die lokale Netzwerkkarten-Ansicht und die Listen-Ports; `fetch_refresh` / `apply_refresh` unterstützt lock-freies inkrementelles Hintergrund-Refresh.
- Gateway-Port-Mapping: Erkennt beim Start das Standard-Gateway und beantragt gemäß RFC 6886 NAT-PMP / RFC 6887 PCP UDP/TCP-Leases, die im Hintergrund nach Leasingfrist verlängert und bei Destruktion freigegeben werden. Jede Anfrage verfügt über eine kurze Timeout-Schwelle; fehlende Gateways oder CI-Umgebungen blockieren das Bootstrapping nicht.

### Verbindungsaufbau, Wiederverwendung und Roaming

- `boot_client_p2p` / `boot_server_p2p`: Dual-Stack-Verbindungsaufbau für einzelne P2P-Sessionen mit Hintergrund-Punching und aktiver Aggregation.
- `boot_mux_client` / `mux_daemon_spray`: Obfuskierte Multi-Session-Verbindungsaufbau über den geteilten Daemon-Port, koordiniertes Spraying bei symmetrischem NAT und TCP-Simultaneous-Open (`obfs_tcp_sim_open`).
- `roam_obfs_udp`: Nach Netzwerkwechsel werden mit neuen UDP-Ports Kandidaten erkannt und bestehende Multipath-Sessionen migriert.
