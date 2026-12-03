# Dvostackové otváranie dier a viaccestný boot

`mpath-boot` oddeľuje proces navádzania spojení viaccestnej aplikácie do samostatného spúšťacieho vrstvu: STUN reflexia, súbežné otváranie dier cez štyri kanály verejnej a prekrývacej/vnútornej siete, UDP preteky, simultánne otvorenie TCP aj prechod na nový port pri strate siete – zdieľané s [msync](https://atomgit.com/net3/mpath/tree/main/msync) a [bbb](https://atomgit.com/net3/mpath/tree/main/bbb).

Podkladové vrstvy: [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip), [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) a [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs).

Klient používa súbežnú spätnú cestu podľa RFC 8305: 200 ms po štarte UDP pichu sa súčasne volajú všetky TCP kandidáti, vyhráva prvý úspešný; ak je UDP blokované, nečeká sa celý okno pichu. Kandidátový profil najprv skenuje lokálne rozhrania; ak chýba verejné alebo ULA IPv6, preskočí sa v6 STUN.

## Použitie a rozhranie

```rust
//! Ukázka konštrukcie zdieľaného portového pohľadu, dvostackového kandidátovho profilu a jasného/krypovaného nosiča.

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
    // Zhrnutie štyroch zdieľaných UDP portov a TCP naslúchacích portov
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // Konštrukcia pichového kandidátovho profilu pre viditeľnú IP peeru a extrakcia zoznamu UDP/TCP adries
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // Null-configuration jasný alebo krypovaný nosič pre nasledujúce navádzanie spojení
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### Prenosové nosiče

- `PlainCarrier`: Priamy prenos cez jasný UDP/TCP na `HioLink`.
- `ObfsCarrier`: Na každú UDP/TCP podcechu sa aplikuje `ObfsLink`, prispôsobený na demultiplex zdieľaného portu.
- `AeadCarrier`: Smerný nosič AES-256-GCM, dva sady kľúčov sa rozširujú len raz a zdieľajú sa cez `Rc` pre všetky pichové socket.

### Portové poľa a kandidátový profil

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: Viaže súbežné v4/v6 kanály verejnej a prekrývacej siete a dokončí STUN reflexiu.
- `SharedBootPool`: Ukladá do cache STUN mapovanie démona, lokálny pohľad na sieťové rozhrania a naslúchacie porty; `fetch_refresh` / `apply_refresh` podporujú bezpamäťové (lock-free) pozadie inkrementálne obnovenie.
- Mapovanie portov brány: pri spustení sa deteguje predvolená bránka, podľa RFC 6886 NAT-PMP / RFC 6887 PCP sa žiada o UDP/TCP záujmové dobežky, v pozadí sa obnovujú podľa životnosti a uvoľnia pri destrukcii. Každá požiadavka má krátky timeout; bez brány alebo v CI prostredí nespomaľuje spustenie.

### Navádzanie, opätovné použitie a prechod

- `boot_client_p2p` / `boot_server_p2p`: Jediné bodovacie dvostackové spojenie a pozadiové teplo agregácia pichu.
- `boot_mux_client` / `mux_daemon_spray`: Viacsessionové krypované navádzanie na zdieľanom démonovom porte, súmerné NAT synergické striekanie a simultánne otvorenie TCP (`obfs_tcp_sim_open`).
- `roam_obfs_udp`: Po prechode siete nový UDP port deteguje a migruje existujúce viaccestné relácie.
