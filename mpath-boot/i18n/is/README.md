# Tvístafla-gatagörn og fjölleiðarræsing

`mpath-boot` dregur tengingarmyndunarferli fjölleiðaforrita út í sjálfstætt ræsilag: STUN-endurspeglun, samhliða gatagörn í fjórum rásum á opinberu neti og yfirbyggingarneti/innaneti, UDP-kapphlaup, samtíma TCP-opnun og vistgang með gáttarbreytingu við netrof, til sameiginlegrar notkunar hjá [msync](https://atomgit.com/net3/mpath/tree/main/msync) og [bbb](https://atomgit.com/net3/mpath/tree/main/bbb).

Grunnútfærslan notar [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip), [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) og [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs).

Biðlarinn beitir samhliða varaferlum samkvæmt RFC 8305: 200 ms eftir að UDP-gatagörn hefst hefur hann samtímis samband við alla TCP-frambjóðendur, sá sem fyrst nær tengingu vinnur, og þegar UDP er læst er ekki lengur beðið út allan gatagörnargluggann. Frambjóðendalýsingin skannar fyrst netviðmót vélarinnar og sleppir v6 STUN ef ekkert opinbert eða ULA IPv6-vistfang er til staðar.

## Notkun og viðmót

```rust
//! Sýnir hvernig útbúa á sameiginlegt gáttayfirlit, tvístafla-frambjóðendalýsingu og hreina/óskýra flutningsmiðla.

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
    // Tekur saman sameiginlegar UDP-gáttir fjögurra brauta og TCP-hlustunargáttir
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // Byggir gatagörnar-frambjóðendalýsingu fyrir IP-vistföng sem mótaðilinn sér og dregur út lista yfir UDP/TCP-vistföng
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // Hreinn eða óskýr flutningsmiðill án stillinga, til notkunar við síðari tengingarmyndun
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### Flutningsmiðlar

- `PlainCarrier`: notar hreinan UDP/TCP-flutning `HioLink` beint.
- `ObfsCarrier`: beitir `ObfsLink` á hverja UDP/TCP-hlutsleið og aðlagast afmargerföldun á sameiginlegum gáttum.
- `AeadCarrier`: stefnubundinn AES-256-GCM-flutningsmiðill þar sem báðar lyklaáætlanir eru aðeins víkkaðar einu sinni og `Rc` deilir þeim með öllum gatagörnarsökklum.

### Gáttarpottur og frambjóðendalýsing

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: binda samhliða v4/v6-rásir á opinberu neti og yfirbyggingarneti og ljúka STUN-endurspeglun.
- `SharedBootPool`: geymir STUN-vörpanir púkans, yfirlit yfir staðbundin netkort og hlustunargáttir í skyndiminni; `fetch_refresh` / `apply_refresh` styðja lásalausa, stigvaxandi endurnýjun í bakgrunni.
- Gáttakortlagning netgáttar: sjálfgefin netgátt er greind strax við ræsingu og um UDP/TCP-leigur er sótt samkvæmt RFC 6886 NAT-PMP / RFC 6887 PCP. Leigunum er endurnýjað í bakgrunni eftir gildistíma þeirra og þeim er sleppt í eyðaranum. Hver beiðni hefur stutt tímamörk og ræsingu er ekki teflt þó engin netgátt sé til staðar eða um CI-umhverfi sé að ræða.

### Tengingarmyndun, margerföldun og vistgangur

- `boot_client_p2p` / `boot_server_p2p`: tvístafla-tengingarmyndun milli jafningja í einni setu og heitur samruni gatagörnar í bakgrunni.
- `boot_mux_client` / `mux_daemon_spray`: óskýr tengingarmyndun margra seta á sameiginlegri gátt púkans, samhæfð úðun samhverfs NAT og samtíma TCP-opnun (`obfs_tcp_sim_open`).
- `roam_obfs_udp`: eftir netskipti er kannað með nýrri UDP-gátt og fyrirliggjandi fjölleiðaseta færð yfir á hana.
