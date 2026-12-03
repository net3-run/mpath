# Kaksoispinon rei’itys ja monipolun alustus

`mpath-boot` erottaa monipolkusovellusten yhteydenmuodostuksen omaksi käynnistyskerroksekseen: STUN-reflektio, rei’itys samanaikaisesti neljällä julkisen verkon ja overlay-/sisäverkon kanavalla, UDP-kilpailu, TCP:n samanaikainen avaus sekä portin vaihtoon perustuva roaming verkkokatkoksen jälkeen [msync](https://atomgit.com/net3/mpath/tree/main/msync):n ja [bbb](https://atomgit.com/net3/mpath/tree/main/bbb):n yhteiseen käyttöön.

Taustalla käytetään [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)-, [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip)-, [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)- ja [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs)-komponentteja.

Asiakas noudattaa RFC 8305:n mukaista rinnakkaista varamekanismia: 200 ms UDP-rei’ityksen käynnistymisen jälkeen se muodostaa samanaikaisesti yhteyden kaikkiin TCP-ehdokkaisiin, ja ensimmäinen onnistunut valitaan. Kun UDP on estetty, ei enää odoteta koko rei’itysikkunaa. Ehdokasprofiilia varten skannataan ensin paikalliset liitännät, ja v6 STUN ohitetaan, jos julkista tai ULA-IPv6-osoitetta ei ole.

## Käyttö ja rajapinnat

```rust
//! Esittää jaettujen porttinäkymien, kaksoispino-ehdokasprofiilien sekä selväkielisten ja obfuskoitujen siirtokanavien rakentamisen.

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
    // Kootaan yhteiskäytössä olevat neljän kaistan UDP-portit ja TCP-kuunteluportti
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // Rakennetaan rei’ityksen ehdokasprofiili vastapuolelle näkyvän IP-osoitteen perusteella ja poimitaan UDP/TCP-osoitelistat
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // Ilman konfigurointia toimivat selväkieliset tai obfuskoidut siirtokanavat valittavaksi myöhempää yhteydenmuodostusta varten
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### Siirtokanavat

- `PlainCarrier`: käyttää suoraan `HioLink`-yhteyden selväkielistä UDP/TCP-siirtoa.
- `ObfsCarrier`: kietoo jokaisen UDP/TCP-alipolun `ObfsLink`-yhteyteen ja sopeutuu jaetun portin demultipleksointiin.
- `AeadCarrier`: suuntasidonnainen AES-256-GCM-siirtokanava, jonka molemmat avainlaajennukset suoritetaan vain kerran ja jaetaan `Rc`:n avulla kaikille rei’ityssoketeille.

### Porttipooli ja ehdokasprofiili

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: sitoo julkisen verkon ja overlay-verkon v4/v6-rinnakkaiskanavat sekä suorittaa STUN-reflektion.
- `SharedBootPool`: tallentaa välimuistiin taustaprosessin STUN-määritykset, paikallisen verkkokorttinäkymän ja kuunteluportit; `fetch_refresh` / `apply_refresh` tukevat lukituksetonta inkrementaalista taustapäivitystä.
- Yhdyskäytävän porttikartoitus: oletusyhdyskäytävä tunnistetaan heti käynnistyksessä, UDP/TCP-varaukset pyydetään RFC 6886 NAT-PMP:n / RFC 6887 PCP:n mukaisesti, taustalla ne uusitaan varausajan mukaan ja vapautetaan destruktorissa. Jokaisessa pyynnössä on lyhyt aikakatkaisu, eikä käynnistys esty, jos yhdyskäytävää ei ole tai ollaan CI-ympäristössä.

### Yhteydenmuodostus, multipleksointi ja roaming

- `boot_client_p2p` / `boot_server_p2p`: yhden istunnon P2P-kaksoispinoyhteyden muodostus sekä rei’ityksen välitön konvergenssi taustalla.
- `boot_mux_client` / `mux_daemon_spray`: monen istunnon obfuskoitu yhteydenmuodostus jaetussa taustaprosessiportissa, symmetrisen NAT:n koordinoitu porttisuihkutus sekä TCP:n samanaikainen avaus (`obfs_tcp_sim_open`).
- `roam_obfs_udp`: verkon vaihdon jälkeen tutkii uutta UDP-porttia ja siirtää olemassa olevan monipolkuistunnon.
