# Bikoizko-ilarako atzipena eta bide anitzeko abiaraztea

`mpath-boot` bide anitzeko aplikazioen lotura-prozesua abiarazte-maila independentedira banatzen du: STUN erreflexioa, internet publikoa eta gainazale-sare/sare barruko lau kanal partekatuen atzipen paraleloan, UDP lasterketa, TCP aldi bereko irekiera eta sare-iraitzean porta-aldaketa, [msync](https://atomgit.com/net3/mpath/tree/main/msync) eta [bbb](https://atomgit.com/net3/mpath/tree/main/bbb) partekatzeko.

Oinarrizko mailan [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip), [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) eta [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) erabiltzen ditu.

Bezeroak RFC 8305 araudetik oharrituriko atzerapen paraleloa jarraitzen du: UDP atzipena hasi eta 200 ms beranduago, TCP hautagai guztiak aldi berean deitzen ditu; lehentasunarekin arrakastatsua irabazle da, eta UDP blokeatuta dagoenean ez du atzipen-lexo osoa zain egoten. Hautagai-profiluak lehenik sare-entzune lokalak eskaneatzen ditu, eta ez badago internet publikorik edo ULA IPv6, orduan v6 STUN saltzatzen da.

## Erabilera eta interfazeak

```rust
//! Partekatutako porta-bista, bikoizko-ilarako hautagai-profilua eta eramal argi/konfuso eraikuntza erakusten du.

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
    // Partekatutako lau ibilbideko UDP portuak eta TCP entzun-portuak laburten ditu
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // Beste alderaren ikusgai dauden IP helbideetan oinarritutako atzipen-hautagai-profilua eraikitzen du, eta UDP/TCP helbide-zerrendak ateratzen ditu
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // Ondoko loturako zero-konfigurazio eramal argia edo konfusia aukeratzeko
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### Garraio-eramaileak

- `PlainCarrier`: `HioLink` eramalaren bidez UDP/TCP garraio argia zuzenean erabiltzen du.
- `ObfsCarrier`: UDP/TCP azpi-bide bakoitzari `ObfsLink` aplikatzen dio, porta partekatuaren desanplifikazioarekin bat etorri daitezan.
- `AeadCarrier`: norabideko AES-256-GCM eramailea; bi gako-eskedulketa bakanzat hedatzen dira, eta `Rc`-k atzipen-socket guztiekin partekatzen ditu.

### Porta-errua eta hautagai-profiluak

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: internet publikoa eta gainazale-sarearen v4/v6 kanal paraleloak lotzen ditu, eta STUN erreflexioa osatzen du.
- `SharedBootPool`: prozesu administratibaren STUN mapa, sare-entzune lokalaren bistak eta entzun-portuak birpetzen ditu; `fetch_refresh` / `apply_refresh` atzealdeko berritze inkrementala blokeorik gabe onartzen du.
- Sare-ate porta-mapaketa: abioan sare-ate lehenetsua detektatzen du, RFC 6886 NAT-PMP / RFC 6887 PCP araudetik oharrituz UDP/TCP alokamentuak eskuratzen ditu, atzealdean alokamentu-aldia berretzen du eta desegokitzera askatzen du. Eskaera bakoitzak denbora-mugaldi laburra du; sare-aterik ez dagoenean edo CI ingurunean, abioa ez da blokeatzen.

### Lotura, birerabilera eta migrazioa

- `boot_client_p2p` / `boot_server_p2p`: sesio bakarreko puntu-puntuko bikoizko-ilarako lotura eta atzealdeko atzipen bida beroa.
- `boot_mux_client` / `mux_daemon_spray`: porta administratibo partekatuaren gainean, sesio anitzeko konfusio-lotura, NAT simetrikoaren spray koordinatua eta TCP aldi bereko irekiera (`obfs_tcp_sim_open`).
- `roam_obfs_udp`: sare-aldaketaren ondoren, UDP porta berriaren bidez detektatzen eta bide anitzeko sesio unikoak migratzen ditu.
