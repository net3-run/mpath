# Perforare dual-stack și inițializare multipath

`mpath-boot` extrage fluxul de stabilire a conexiunilor pentru aplicațiile multipath într-un strat independent de inițializare: reflexie STUN, perforare concurentă pe patru canale pentru rețele publice și overlay/interne, cursă UDP, deschidere simultană TCP și roaming cu schimbarea portului după pierderea conectivității, utilizat în comun de [msync](https://atomgit.com/net3/mpath/tree/main/msync) și [bbb](https://atomgit.com/net3/mpath/tree/main/bbb).

Se bazează pe [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip), [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) și [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs).

Clientul aplică revenirea concurentă conform RFC 8305: la 200 ms după pornirea perforării UDP, inițiază simultan conexiuni către toți candidații TCP, iar primul care reușește câștigă; când UDP este blocat, nu mai așteaptă expirarea întregii ferestre de perforare. Profilul candidaților scanează mai întâi interfețele locale, iar în absența unei adrese IPv6 publice sau ULA omite STUN v6.

## Utilizare și interfețe

```rust
//! Demonstrează construirea unei reprezentări a porturilor partajate, a unui profil de candidați dual-stack și a unor suporturi în clar/ofuscate.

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
    // Agregă porturile UDP partajate pentru cele patru căi și portul de ascultare TCP
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // Construiește profilul de candidați pentru perforare pe baza IP-urilor vizibile pentru partener și extrage lista de adrese UDP/TCP
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // Suporturi în clar sau ofuscate, fără configurare, disponibile pentru a fi alese la stabilirea ulterioară a conexiunii
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### Suporturi de transport

- `PlainCarrier`: utilizează direct transportul UDP/TCP în clar oferit de `HioLink`.
- `ObfsCarrier`: aplică `ObfsLink` fiecărei subcăi UDP/TCP, pentru compatibilitate cu demultiplexarea pe porturi partajate.
- `AeadCarrier`: suport AES-256-GCM direcțional; cele două planificări de chei sunt extinse o singură dată și partajate prin `Rc` cu toate soclurile de perforare.

### Pool de porturi și profil de candidați

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: leagă canalele concurente v4/v6 pentru rețelele publice și overlay și finalizează reflexia STUN.
- `SharedBootPool`: memorează în cache mapările STUN ale daemonului, reprezentarea plăcilor de rețea locale și porturile de ascultare; `fetch_refresh` / `apply_refresh` permit actualizarea incrementală în fundal, fără lacăte.
- Maparea porturilor pe gateway: sondează gateway-ul implicit la pornire, solicită alocări temporare UDP/TCP conform RFC 6886 NAT-PMP / RFC 6887 PCP, le reînnoiește în fundal în funcție de durata de valabilitate și le eliberează la distrugere. Fiecare cerere are un timeout scurt, astfel încât inițializarea nu este blocată nici atunci când nu există un gateway, nici într-un mediu CI.

### Stabilirea conexiunilor, multiplexare și roaming

- `boot_client_p2p` / `boot_server_p2p`: stabilirea unei conexiuni punct-la-punct dual-stack cu o singură sesiune și convergența rapidă a perforării în fundal.
- `boot_mux_client` / `mux_daemon_spray`: stabilirea de conexiuni ofuscate cu sesiuni multiple pe portul partajat al daemonului, pulverizare coordonată pentru NAT simetric și deschidere simultană TCP (`obfs_tcp_sim_open`).
- `roam_obfs_udp`: după schimbarea rețelei, sondează folosind un nou port UDP și migrează sesiunea multipath existentă.
