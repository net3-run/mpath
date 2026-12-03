# Oboustackové prorážení a vícestupňové navoďování

`mpath-boot` abstrahuje proces navazování spojení vícestupňových aplikací do samostatné bootstrap vrstvy: STUN reflexe, současný prorážení čtyř kanálů přes veřejnou, overlay a interní síť, UDP závod, současná otevření TCP a roaming se změnou portu při ztrátě sítě – slouží společně pro [msync](https://atomgit.com/net3/mpath/tree/main/msync) a [bbb](https://atomgit.com/net3/mpath/tree/main/bbb).

Na nižší úrovni používá [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip), [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) a [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs).

Klient provádí konkurentní fallback dle RFC 8305: po startu UDP prorážení za 200 ms současně volá všechny TCP kandidáty, vyhrává ten, kdo uspěje jako první; při blokování UDP se již nečeká na celý prorážecí okno. Profil kandidátů nejprve skenuje lokální rozhraní; pokud není k dispozici veřejné nebo ULA IPv6, v6 STUN se přeskočí.

## Použití a rozhraní

```rust
//! Ukázka konstrukce sdíleného pohledu na porty, oboustackového profilu kandidátů a plain/obfuskovaného nosiče.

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
    // Sestaví sdílené čtyřdráhové UDP porty a TCP porty pro naslouchání
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // Vytvoří profil kandidátů pro prorážení na základě IP viditelných pro protějšek a extrahuje seznamy UDP/TCP adres
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // Zero-config plain nebo obfuskovaný nosič pro pozdější navazování spojení
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### Přenosový nosič

- `PlainCarrier`: používá přímo plain UDP/TCP přenos prostřednictvím `HioLink`.
- `ObfsCarrier`: aplikuje `ObfsLink` na každou UDP/TCP podpásmo, přizpůsobeno demultiplexingu sdíleného portu.
- `AeadCarrier`: směrový AES-256-GCM nosič, dva klíčové kalendáře se rozšiřují pouze jednou a sdílí se přes `Rc` pro všechny prorážecí sokety.

### Pool portů a profil kandidátů

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: naváže v4/v6 současných kanálů přes veřejnou a overlay síť a dokončí STUN reflexi.
- `SharedBootPool`: ukládá do cache STUN mapování démona, pohled na lokální síťové karty a porty pro naslouchání; `fetch_refresh` / `apply_refresh` umožňují bez zámkového inkrementální obnovu na pozadí.
- Mapování portů brány: při startu se detekuje výchozí brána, podle RFC 6886 NAT-PMP / RFC 6887 PCP se žádá o UDP/TCP nájem, na pozadí se obnovuje podle období nájmů a uvolní se při destrukci. Každý požadavek má krátký timeout; absence brány nebo CI prostředí neblokuje bootstrap.

### Navazování spojení, opětovné použití a roaming

- `boot_client_p2p` / `boot_server_p2p`: bodové spojení jedné relace obou stacků a tepelné sbírání pozadí prorážení.
- `boot_mux_client` / `mux_daemon_spray`: vícerelace obfuskované spojení na sdíleném démonovém portu, koordinovaný výstřel symetrického NAT a současná otevření TCP (`obfs_tcp_sim_open`).
- `roam_obfs_udp`: po přepojení sítě detekuje nový UDP port a migruje stávající vícestupňové spojení.
