# Dual-stack lyukasztás és többútvonalú indítás

`mpath-boot` a többútvonalú alkalmazások kapcsolatfelvétel-folyamatát különálló bootstrap réteggé emeli ki: STUN reflexió, nyilvános és overlay/belső hálózati négy csatornás párhuzamos lyukasztás, UDP-verseny, TCP egyidejű megnyitás, valamint hálózati megszakítás esetén portváltásos vándorlás – a [msync](https://atomgit.com/net3/mpath/tree/main/msync) és a [bbb](https://atomgit.com/net3/mpath/tree/main/bbb) közös használatára.

Alsórétegként [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip), [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) és [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) használata.

A klientus az RFC 8305 szerint párhuzamos fallback-ot hajt végre: a UDP lyukasztás 200 ms-es indítása után az összes TCP jelöltet egyidejűleg felhívja, az első sikeres nyer; ha a UDP-t elzárják, nem várja meg a teljes lyukasztási ablakot. A jelöltprofil először a helyi interfészeket szkenneli; ha nincs nyilvános vagy ULA IPv6, kihagyja a v6 STUN-t.

## Használat és interfészek

```rust
//! Megmutatja a megosztott portnézet, a dual-stack jelöltprofil és a plain/obfs hordozók konstrukcióját.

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
    // Összefoglalja a négy sávos megosztott UDP portokat és a TCP figyelőportokat
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // Lyukasztás-jelöltprofil építése a távoli látható IP alapján, UDP/TCP címlista kinyerésével
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // Konfigúrálás nélküli plain vagy obfs hordozók a későbbi kapcsolatfelvételhez
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### Átviteli hordozók

- `PlainCarrier`: közvetlenül az `HioLink` plain UDP/TCP átvitelét használja.
- `ObfsCarrier`: minden UDP/TCP alútvonalra `ObfsLink`-et alkalmaz, a megosztott port demultiplexálásához.
- `AeadCarrier`: irányfüggő AES-256-GCM hordozó; a két kulcsütemezési sémát csak egyetlen alkalommal bővítik ki, és `Rc`-ön keresztül megoszlik az összes lyukasztási szokett között.

### Porttár és jelöltprofil

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: nyilvános és overlay hálózati v4/v6 párhuzamos csatornák kötése, valamint STUN reflexió végrehajtása.
- `SharedBootPool`: a daemon STUN-leképezéseit, a helyi hálózati kártya nézetét és a figyelőportokat cache-ben tartja; a `fetch_refresh` / `apply_refresh` zárolás nélküli, háttérben futó inkrementális frissítést tesz lehetővé.
- Gateway portmapping: induláskor az alapértelmezett gateway-t figyeli, RFC 6886 NAT-PMP / RFC 6887 PCP szerinti UDP/TCP lease-eket kér, háttérben az lejárta szerint megújítja, és elpusztításkor felszabadítja. Minden kérelem rövid timeout-tal rendelkezik; gateway hiánya vagy CI környezet nem blokkolja a bootstrappot.

### Kapcsolatfelvétel, újrahasználat és vándorlás

- `boot_client_p2p` / `boot_server_p2p`: egyetlen session p2p dual-stack kapcsolatfelvétel és háttér lyukasztás forró aggregálása.
- `boot_mux_client` / `mux_daemon_spray`: megosztott daemon porton több session obfs kapcsolatfelvétel, szimmetrikus NAT szinergikus spray és TCP egyidejű megnyitás (`obfs_tcp_sim_open`).
- `roam_obfs_udp`: hálózati váltás után új UDP porttal vizsgálat és a meglévő többútvonalú session migrálása.
