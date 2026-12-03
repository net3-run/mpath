# Perforación de dobre pila e arranque multirruta

`mpath-boot` extrae o fluxo de establecemento de conexións das aplicacións multirruta nunha capa de arranque independente: reflexión STUN, perforación concurrente por catro canais na rede pública e na rede superposta/interna, carreira UDP, apertura simultánea de TCP e itinerancia con cambio de porto tras perder a rede, para uso compartido por [msync](https://atomgit.com/net3/mpath/tree/main/msync) e [bbb](https://atomgit.com/net3/mpath/tree/main/bbb).

Na capa inferior emprega [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip), [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) e [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs).

O cliente realiza un retroceso concurrente segundo RFC 8305: 200 ms despois de iniciar a perforación UDP, marca simultaneamente todos os candidatos TCP; gaña o primeiro que teña éxito e, cando UDP está bloqueado, xa non agarda a que transcorra toda a xanela de perforación. O perfil de candidatos analiza primeiro as interfaces locais e omite STUN v6 se non hai ningún enderezo IPv6 público ou ULA.

## Uso e interfaces

```rust
//! Demostra a construción dunha vista de portos compartidos, un perfil de candidatos de dobre pila e portadores en claro/ofuscados.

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
    // Resume os portos UDP das catro vías compartidas e o porto de escoita TCP
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // Constrúe o perfil de candidatos de perforación para os IP visibles polo par e extrae as listas de enderezos UDP/TCP
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // Portadores en claro ou ofuscados de configuración cero para escoller en conexións posteriores
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### Portadores de transporte

- `PlainCarrier`: usa directamente o transporte UDP/TCP en claro de `HioLink`.
- `ObfsCarrier`: aplica `ObfsLink` a cada subruta UDP/TCP para adaptarse á desmultiplexación de portos compartidos.
- `AeadCarrier`: portador AES-256-GCM direccional; as dúas planificacións de claves expándense unha soa vez e `Rc` compárteas con todos os sockets de perforación.

### Reserva de portos e perfil de candidatos

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: vinculan canais concurrentes v4/v6 nas redes pública e superposta, e completan a reflexión STUN.
- `SharedBootPool`: almacena en caché os mapeos STUN do daemon, a vista das tarxetas de rede locais e os portos de escoita; `fetch_refresh` / `apply_refresh` permiten actualizacións incrementais en segundo plano sen bloqueos.
- Mapeo de portos da pasarela: ao arrancar, detecta a pasarela predeterminada e solicita concesións UDP/TCP mediante RFC 6886 NAT-PMP / RFC 6887 PCP; rennóvaas en segundo plano segundo a súa duración e libéraas na destrución. Cada solicitude ten un tempo de espera curto, de modo que a ausencia de pasarela ou un entorno de CI non bloquean o arranque.

### Establecemento de conexións, multiplexación e itinerancia

- `boot_client_p2p` / `boot_server_p2p`: establecemento de conexións punto a punto de dobre pila nunha única sesión e converxencia en quente da perforación en segundo plano.
- `boot_mux_client` / `mux_daemon_spray`: establecemento de conexións ofuscadas de múltiples sesións no porto compartido do daemon, pulverización coordinada en NAT simétrico e apertura simultánea de TCP (`obfs_tcp_sim_open`).
- `roam_obfs_udp`: tras cambiar de rede, sonda cun novo porto UDP e migra a sesión multirruta existente.
