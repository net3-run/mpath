# Dvojni-stack prebijanje in večpotni zagon

`mpath-boot` izvleče postopek vzpostavljanja povezave večpotnih aplikacij v samostojen zagonni sloj: STUN odboj, vzporedno prebijanje po štirih kanalih javnega in overlay/ogrmene omrežja, UDP dirkanje, sočasno odprtje TCP ter roving z menjavo porta ob izgubi omrežja – skupno za [msync](https://atomgit.com/net3/mpath/tree/main/msync) in [bbb](https://atomgit.com/net3/mpath/tree/main/bbb).

Podlaga uporablja [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip), [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) in [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs).

Stran klienta se po RFC 8305 vzporedno umika: 200 ms po zagonu UDP prebijanja sočasno pokliče vse TCP kandidate, kjer zmaga tisti, ki uspe prvi; kadar je UDP blokirano, ne čaka celotnega okna za prebijanje. Profil kandidatov najprej skenira lokalni vmesniki in v primeru odsotnosti javnega ali ULA IPv6 preskoči v6 STUN.

## Uporaba in vmesniki

```rust
//! Demo: gradnja skupnega pogleda portov, dvojni-stack profil kandidatov ter odprte/zmešane nosilce.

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
    // Skupni pregled štirih UDP tir in TCP poslušalnih portov
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // Gradnja profila kandidatov za prebijanje glede na vidni IP drugega konca ter izvoz seznama UDP/TCP naslovov
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // Brezkonfiguracijski odprt ali zmešan nosilec za kasnejši izbor pri vzpostavljanju povezave
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### Prenosni nosilci

- `PlainCarrier`: neposredni odprt UDP/TCP prenos prek `HioLink`.
- `ObfsCarrier`: za vsako UDP/TCP podpot uporabi `ObfsLink`, prilagojeno demultiplexiranju skupnih portov.
- `AeadCarrier`: usmerjen AES-256-GCM nosilec; dva niza ključev se razširi le enkrat in deli prek `Rc` vsem soketom za prebijanje.

### Skupina portov in profil kandidatov

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: veže vzporedne v4/v6 kanale javnega in overlay omrežja ter zaključi STUN odboj.
- `SharedBootPool`: predpomni STUN preslikave, lokalni pogled mrežnih kartic in poslušalne porte; `fetch_refresh` / `apply_refresh` omogoča brez-zakleno ozadno inkrementalno osvežitev.
- Preslikava portov vrat: ob zagonu opazi privzeta vrata, po RFC 6886 NAT-PMP / RFC 6887 PCP zahteva UDP/TCP najem, v ozadju podaljšuje po najemni dobi in sprosti ob uničenju. Vsaka zahteva ima kratek časovni limit; odsotnost vrat ali CI okolje ne blokira zagona.

### Vzpostavljanje povezave, ponovna uporaba in roving

- `boot_client_p2p` / `boot_server_p2p`: P2P vzpostavljanje po eni seji z dvojni-stack in toplotno združevanje ozadnega prebijanja.
- `boot_mux_client` / `mux_daemon_spray`: zmešano vzpostavljanje več sej na skupnem demon portu, kooperativni pršil simetričnega NAT ter sočasno odprtje TCP (`obfs_tcp_sim_open`).
- `roam_obfs_udp`: po preklopu omrežja z novim UDP portom preveri in prenese obstoječe večpotne seje.
