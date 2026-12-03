# To-stakk-hullboring og multipath-oppstart

`mpath-boot` abstraherer oppsettingsprosess for multipath-applikasjonar til ein eigen oppstartslag: STUN-refleksjon, samtidleg hullboring på fire kanalar (offentleg nett, overlay-nett/intranett), UDP-kapp, samstundesvis TCP-åpning og portbyte ved nettbrudd, del mellom [msync](https://atomgit.com/net3/mpath/tree/main/msync) og [bbb](https://atomgit.com/net3/mpath/tree/main/bbb).

Underlaget brukar [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip), [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) og [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs).

Klienten utfører samtidleg tilbaketrekk ifølgje RFC 8305: etter 200 ms med UDP-hullboring startar samstundesvis oppring til alle TCP-kandidatar, den som først lykkast vinn, og når UDP er blokkert ventar ein ikkje heilt til hullboringa er fullført. Kandidatportretettet skannar fyrst lokale grensesnitt; ved manglande offentleg eller ULA IPv6 hoppast v6 STUN over.

## Bruk og grensesnitt

```rust
//! Demo: bygg deleleg portvisning, to-stakk-kandidatportrett og klarskrift- eller kryptert bærer.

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
    // Samlar fire felles UDP-portar og TCP-lytteportar
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // Bygg hullboring-kandidatportrett basert på synleg IP hos motparten og trekk ut UDP/TCP-adresselister
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // Konfigurasjonsfri klarskrift- eller kryptert bærer for vidare tilknyting
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### Transportbærer

- `PlainCarrier`: brukar `HioLink` direkte for klarskrift UDP/TCP-transport.
- `ObfsCarrier`: legg `ObfsLink` på kvart UDP/TCP-underveg, tilpassa deling av portar.
- `AeadCarrier`: retningsavhengig AES-256-GCM-bærer, to nøkkelordningar blir berre utvida eine gong og delast via `Rc` til alle hullboringssokklar.

### Portpool og kandidatportrett

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: binder to-stakk v4/v6-kanalar for offentleg nett og overlay-nett og fullfører STUN-refleksjon.
- `SharedBootPool`: korslagrar STUN-mapping for daemonen, lokal grensesnittvisning og lytteportar; `fetch_refresh` / `apply_refresh` støttar låsfri bakgrunnsoppdatering.
- Gateway-portmapping: ved oppstart testast standard-gateway, og UDP/TCP-leiar blir reserverte ifølgje RFC 6886 NAT-PMP / RFC 6887 PCP. Bakgrunnsforlenging skjer ifølgje leiaren, og leiar blir frigjorde ved øydelegging. Kvar førespurn har kort timeout; manglande gateway eller CI-miljø blokkerer ikkje oppstartsprosess.

### Tilknyting, gjenbruk og roaming

- `boot_client_p2p` / `boot_server_p2p`: ein-økt P2P to-stakk tilknyting og bakgrunns-hullboring med varm konvergens.
- `boot_mux_client` / `mux_daemon_spray`: fleir-økt kryptert tilknyting på delte daemon-portar, samordna spray ved symmetrisk NAT og samstundesvis TCP-åpning (`obfs_tcp_sim_open`).
- `roam_obfs_udp`: etter nettskifte testast med ny UDP-port og eksisterande multipath-sesjon migreres.
