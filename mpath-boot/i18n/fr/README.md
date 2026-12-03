# Perforation NAT double pile et amorçage multipath

`mpath-boot` extrait le processus d'établissement de connexion des applications multipath dans une couche d'amorçage indépendante : réflexion STUN, perforation NAT concurrente à quatre canaux (Internet public et réseau overlay/réseau interne), compétition UDP, ouverture TCP simultanée et itinérance avec changement de port en cas de coupure réseau, mutualisée par [msync](https://atomgit.com/net3/mpath/tree/main/msync) et [bbb](https://atomgit.com/net3/mpath/tree/main/bbb).

S'appuie sur [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip), [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) et [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs).

Le client applique le repli concurrent de la RFC 8305 : 200 ms après le lancement de la perforation NAT UDP, il compose simultanément tous les candidats TCP ; le premier qui réussit l'emporte, et si l'UDP est bloqué, il n'attend plus la totalité de la fenêtre de perforation. Le profil des candidats commence par scanner les interfaces locales ; en l'absence d'IPv6 publique ou ULA, le STUN v6 est ignoré.

## Utilisation et interface

```rust
//! Démontre la construction d'une vue de ports partagés, d'un profil de candidats double pile et de transports en clair/obscurcis.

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
    // Agrège les ports UDP des quatre voies partagés et le port TCP d'écoute
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // Construit le profil des candidats de perforation NAT pour l'adresse IP visible par le pair, et extrait la liste des adresses UDP/TCP
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // Transport en clair ou obscurci sans configuration, à utiliser lors des établissements de connexion ultérieurs
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### Transports

- `PlainCarrier` : utilise directement le transport UDP/TCP en clair de `HioLink`.
- `ObfsCarrier` : applique `ObfsLink` à chaque sous-chemin UDP/TCP, adapté au démultiplexage des ports partagés.
- `AeadCarrier` : transport AES-256-GCM directionnel ; deux calendriers de clés ne sont étendus qu'une seule fois et partagés via `Rc` entre toutes les sockets de perforation NAT.

### Pool de ports et profil des candidats

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch` : lie les canaux concurrents v4/v6 d'Internet public et du réseau overlay, et effectue la réflexion STUN.
- `SharedBootPool` : met en cache les mappings STUN du démon, la vue des interfaces réseau locales et les ports d'écoute ; `fetch_refresh` / `apply_refresh` prennent en charge le rafraîchissement incrémental en arrière-plan sans verrou.
- Mappage de ports de passerelle : au démarrage, détecte la passerelle par défaut, demande des baux UDP/TCP selon la RFC 6886 NAT-PMP / la RFC 6887 PCP, renouvelle en arrière-plan selon la durée du bail et libère à la destruction. Chaque requête a un court délai d'attente ; l'absence de passerelle ou un environnement CI ne bloque pas l'amorçage.

### Établissement de connexion, multiplexage et itinérance

- `boot_client_p2p` / `boot_server_p2p` : établissement de connexion point à point double pile pour une session unique et agrégation à chaud de la perforation NAT en arrière-plan.
- `boot_mux_client` / `mux_daemon_spray` : établissement de connexions multisession obscurcies sur un port démon partagé, projection coordonnée via NAT symétrique et ouverture TCP simultanée (`obfs_tcp_sim_open`).
- `roam_obfs_udp` : après un changement de réseau, sonde avec un nouveau port UDP et migre les sessions multipath existantes.
