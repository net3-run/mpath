# Perforació NAT de doble pila i arrencada multiruta

`mpath-boot` abstrau el procés d'establiment de connexions de les aplicacions multiruta en una capa d'arrencada independent: reflexió STUN, perforació concurrent per quatre canals de xarxa pública i de superposició/intranet, cursa UDP, obertura simultània de TCP i itinerància amb canvi de port després d'una desconnexió, per a ús compartit de [msync](https://atomgit.com/net3/mpath/tree/main/msync) i [bbb](https://atomgit.com/net3/mpath/tree/main/bbb).

La capa inferior utilitza [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip), [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) i [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs).

El client aplica un mecanisme de connexió de reserva concurrent segons l'RFC 8305: 200 ms després d'iniciar la perforació UDP, inicia connexions amb tots els candidats TCP alhora; guanya el primer que té èxit i, quan la UDP està blocada, ja no cal esperar que s'esgoti tota la finestra de perforació. Per crear el perfil de candidats, primer s'exploren les interfícies locals; si no hi ha cap adreça IPv6 pública o ULA, s'omet el STUN per a v6.

## Ús i interfícies

```rust
//! Demostra com construir una vista de ports compartits, un perfil de candidats de doble pila i portadors en text pla/ofuscats.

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
    // Recull els ports UDP compartits dels quatre carrils i els ports d'escolta TCP
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // Construeix un perfil de candidats de perforació segons les IP visibles per a l'extrem remot i n'extreu les llistes d'adreces UDP/TCP
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // Portadors en text pla o ofuscats sense configuració, disponibles per a l'establiment de connexions posteriors
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### Portadors de transport

- `PlainCarrier`: utilitza directament el transport UDP/TCP en text pla de `HioLink`.
- `ObfsCarrier`: aplica `ObfsLink` a cada subruta UDP/TCP i s'adapta a la desmultiplexació de ports compartits.
- `AeadCarrier`: portador AES-256-GCM direccional; els dos esquemes de claus només s'expandeixen una vegada i `Rc` els comparteix amb tots els sòcols de perforació.

### Conjunt de ports i perfil de candidats

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: vincula els canals concurrents v4/v6 de la xarxa pública i de la xarxa de superposició, i completa la reflexió STUN.
- `SharedBootPool`: emmagatzema a la memòria cau les assignacions STUN del dimoni, la vista de les targetes de xarxa locals i els ports d'escolta; `fetch_refresh` / `apply_refresh` admeten una actualització incremental en segon pla sense bloquejos.
- Mapatge de ports de la passarel·la: en arrencar, detecta la passarel·la predeterminada i sol·licita lloguers UDP/TCP mitjançant NAT-PMP (RFC 6886) / PCP (RFC 6887); en segon pla, els renova segons la durada del lloguer i els allibera en destruir-se. Cada sol·licitud té un temps d'espera curt; si no hi ha cap passarel·la o en un entorn de CI, l'arrencada no es bloqueja.

### Establiment de connexions, multiplexació i itinerància

- `boot_client_p2p` / `boot_server_p2p`: establiment de connexions punt a punt de doble pila en una sola sessió i convergència en calent de la perforació en segon pla.
- `boot_mux_client` / `mux_daemon_spray`: establiment de connexions ofuscades multisessió al port compartit del dimoni, dispersió coordinada per a NAT simètric i obertura simultània de TCP (`obfs_tcp_sim_open`).
- `roam_obfs_udp`: després d'un canvi de xarxa, utilitza un port UDP nou per sondejar i migrar la sessió multiruta existent.
