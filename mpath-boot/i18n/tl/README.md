# Dual-stack na hole punching at multipath bootstrapping

Ang `mpath-boot` ay hiwalay na boot layer para sa proseso ng pagkakonekta ng multi-path app: STUN reflection, concurrent port-punching sa apat na channel ng public at overlay/intranet, UDP racing, TCP simultaneous open, at port-roaming kapag nawala ang network, na ginagamit kasama ng [msync](https://atomgit.com/net3/mpath/tree/main/msync) at [bbb](https://atomgit.com/net3/mpath/tree/main/bbb).

Sa ibabang layer, ginagamit ang [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip), [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio), at [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs).

Ang client ay sumusunod sa concurrent fallback ng RFC 8305: pagkatapos ng 200 ms sa UDP punch start, sabay-sabay na dial ang lahat ng TCP candidates; ang unang matagumpay ang mananalo, at kapag na-block ang UDP, hindi na hihintain ang buong punch window. Ang candidate profile ay ina-scan muna ang mga lokal na interface; kapag walang public o ULA IPv6, ini-skip ang v6 STUN.

## Paggamit at Interface

```rust
//! Demo ng pagbuo ng shared port view, dual-stack candidate profile at plaintext/obfuscated carrier.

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
    // Pagbuo ng shared apat-lane UDP port at TCP listen port
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // Pagbuo ng punch candidate profile batay sa peer-visible IP, at pag-extract ng UDP/TCP address list
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // Zero-config plaintext o obfuscated carrier para sa susunod na connection
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### Transport Carrier

- `PlainCarrier`: direktang gumagamit ng plaintext UDP/TCP transport ng `HioLink`.
- `ObfsCarrier`: ginagamit ang `ObfsLink` sa bawat UDP/TCP sub-path, na naaangkop sa shared port demultiplexing.
- `AeadCarrier`: directional AES-256-GCM carrier; ang dalawang key schedule ay i-extend lang isang beses at ginagamit ng `Rc` sa lahat ng punch socket.

### Port Pool at Candidate Profile

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: nakakabind ng concurrent na v4/v6 channel ng public at overlay network, at nagtapos ng STUN reflection.
- `SharedBootPool`: nag-cache ng STUN mapping ng daemon, local NIC view at listen port; ang `fetch_refresh` / `apply_refresh` ay sumusuport sa lock-free background incremental refresh.
- Gateway port mapping: sa pag-start, sinusukat na ang default gateway; ayon sa RFC 6886 NAT-PMP / RFC 6887 PCP, hinihiling ang UDP/TCP lease, sa background ay i-renew base sa lease period at i-release sa destructor. Bawat request ay may short timeout; sa walang gateway o CI environment, hindi i-block ang boot.

### Connection, Reuse at Roaming

- `boot_client_p2p` / `boot_server_p2p`: single-session P2P dual-stack connection at background punch hot convergence.
- `boot_mux_client` / `mux_daemon_spray`: multi-session obfuscated connection sa shared daemon port, symmetric NAT coordinated spray at TCP simultaneous open (`obfs_tcp_sim_open`).
- `roam_obfs_udp`: pagkatapos ng network switch, sinusukat gamit ang bagong UDP port at inaalipin ang existing multi-path session.
