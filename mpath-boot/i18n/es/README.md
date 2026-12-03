# Perforación de agujeros de doble pila y arranque multipath

`mpath-boot` abstrae el flujo de establecimiento de conexión de las aplicaciones multipath en una capa de arranque independiente: reflexión STUN, perforación de agujeros concurrente en los cuatro canales de red pública y red superpuesta/interna, UDP racing, apertura TCP simultánea y roaming con cambio de puerto tras pérdida de red, compartido por [msync](https://atomgit.com/net3/mpath/tree/main/msync) y [bbb](https://atomgit.com/net3/mpath/tree/main/bbb).

La capa inferior utiliza [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip), [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) y [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs).

El cliente aplica fallback concurrente conforme a RFC 8305: 200 ms después de iniciar la perforación de agujeros UDP, marca simultáneamente todos los candidatos TCP; gana el primero que tenga éxito, y cuando UDP está bloqueado deja de esperar toda la ventana de perforación. El perfil de candidatos escanea primero las interfaces locales; si no hay IPv6 pública o ULA, omite STUN v6.

## Uso e interfaces

```rust
//! Demuestra la construcción de una vista de puertos compartidos, un perfil de candidatos de doble pila y portadores en claro/ofuscados.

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
    // Agrupa los puertos UDP compartidos de cuatro carriles y los puertos de escucha TCP
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // Construye el perfil de candidatos de perforación de agujeros para la IP visible del par y extrae la lista de direcciones UDP/TCP.
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // Portadores en claro u ofuscados sin configuración para elegir en el establecimiento posterior de conexión.
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### Portadores de transporte

- `PlainCarrier`: utiliza directamente la transmisión UDP/TCP en claro de `HioLink`.
- `ObfsCarrier`: envuelve cada subruta UDP/TCP con `ObfsLink`, adaptándose a la demultiplexación de puertos compartidos.
- `AeadCarrier`: portador AES-256-GCM direccional; las dos programaciones de claves se expanden una sola vez y se comparten mediante `Rc` con todos los sockets de perforación de agujeros.

### Pool de puertos y perfil de candidatos

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: enlazan canales concurrentes v4/v6 de red pública y red superpuesta, y completan la reflexión STUN.
- `SharedBootPool`: almacena en caché el mapeo STUN del daemon, la vista de las interfaces de red locales y los puertos de escucha; `fetch_refresh` / `apply_refresh` permiten actualizaciones incrementales en segundo plano sin bloqueos.
- Mapeo de puertos de la puerta de enlace: al iniciar, detecta la puerta de enlace predeterminada, solicita concesiones UDP/TCP según RFC 6886 NAT-PMP / RFC 6887 PCP, las renueva en segundo plano según el plazo de concesión y las libera al destruirse. Cada solicitud tiene un tiempo de espera corto; si no hay puerta de enlace o en entornos CI, no se bloquea el arranque.

### Establecimiento de conexión, reutilización y roaming

- `boot_client_p2p` / `boot_server_p2p`: establecimiento de conexión punto a punto de doble pila para una sola sesión y agregación en caliente de perforación de agujeros en segundo plano.
- `boot_mux_client` / `mux_daemon_spray`: establecimiento de conexiones ofuscadas multisensión sobre el puerto compartido del daemon, spray cooperativo de NAT simétrico y apertura TCP simultánea (`obfs_tcp_sim_open`).
- `roam_obfs_udp`: tras un cambio de red, sondea con un nuevo puerto UDP y migra las sesiones multipath existentes.
