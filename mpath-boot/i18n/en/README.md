# Dual-Stack Hole Punching and Multi-Path Bootstrapping

`mpath-boot` abstracts the connection-establishment flow for multi-path applications into a standalone bootstrapping layer: STUN reflection, concurrent hole punching across four channels (public, overlay, and intranet), UDP racing, TCP simultaneous open, and network-failover port roaming—shared by [msync](https://atomgit.com/net3/mpath/tree/main/msync) and [bbb](https://atomgit.com/net3/mpath/tree/main/bbb).

Built on top of [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip), [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio), and [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs).

The client performs RFC 8305 concurrent fallback: after the UDP punch starts, all TCP candidates are dialed simultaneously 200 ms in—first success wins, and if UDP is blocked the full punch window is no longer waited out. The candidate profile first scans local interfaces; v6 STUN is skipped when no public or ULA IPv6 is available.

## Usage and Interfaces

```rust
//! Demo: constructing a shared port view, dual-stack candidate profile, and plain/obfuscated carriers.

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
    // Aggregate the four shared UDP lane ports and TCP listen ports
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // Build a punch candidate profile for the peer's visible IPs and extract UDP/TCP address lists
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // Zero-config plain or obfuscated carriers for subsequent connection establishment
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### Transport Carriers

- `PlainCarrier`: Plain UDP/TCP transport using `HioLink` directly.
- `ObfsCarrier`: Applies `ObfsLink` to each UDP/TCP sub-path, adapting to shared-port demultiplexing.
- `AeadCarrier`: Directional AES-256-GCM carrier; the two key schedules are expanded once and shared via `Rc` to all punch sockets.

### Port Pools and Candidate Profiles

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: Bind concurrent v4/v6 channels on public and overlay networks, and complete STUN reflection.
- `SharedBootPool`: Caches the daemon's STUN mappings, local NIC view, and listen ports; `fetch_refresh` / `apply_refresh` support lock-free background incremental refresh.
- Gateway port mapping: probes the default gateway at startup, requests UDP/TCP leases via RFC 6886 NAT-PMP / RFC 6887 PCP, renews in the background per lease period, and releases on drop. Each request carries a short timeout; a missing gateway or CI environment will not block bootstrapping.

### Connection, Reuse, and Roaming

- `boot_client_p2p` / `boot_server_p2p`: Single-session peer-to-peer dual-stack connection establishment with background punch hot aggregation.
- `boot_mux_client` / `mux_daemon_spray`: Multi-session obfuscated connection on the shared daemon port, symmetric NAT coordinated spraying, and TCP simultaneous open (`obfs_tcp_sim_open`).
- `roam_obfs_udp`: After a network switch, probe with a new UDP port and migrate existing multi-path sessions.
