# Dvostruki stack: probijanje rupa i pokretanje višestrukih putanja

`mpath-boot` izdvaja tok uspostavljanja veze za aplikacije višestrukih putanja u nezavisni sloj pokretanja: STUN refleksija, paralelno probijanje rupa kroz četiri kanala (javna mreža i prekrivajuća/rede mreža), UDP takmičenje, istovremeno otvaranje TCP i roaming promenom porta pri gubitku konekcije, zajednički za [msync](https://atomgit.com/net3/mpath/tree/main/msync) i [bbb](https://atomgit.com/net3/mpath/tree/main/bbb).

U podlogi se koriste [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip), [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) i [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs).

Klijent koristi paralelni fallback po RFC 8305: UDP probijanje se pokreće, nakon 200 ms istovremeno se dirlaju svi TCP kandidati, ko prvi uspeje pobeđuje; ako je UDP blokiran, ne čeka se ceo prozor probijanja. Profil kandidata prvo skenira lokalne interfejse; ako nema javne adrese niti ULA IPv6, preskače se v6 STUN.

## Upotreba i interfejs

```rust
//! Demonstracija konstrukcije zajedničkog pregleda porta, dvostruko-protokolnog profila kandidata i jasnog/mešanog nosača.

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
    // Agregacija zajedničkih UDP porta četiri trake i TCP porta za poslušanje
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // Konstrukcija profila kandidata za probijanje prema vidljivoj IP adresi druge strane, uz ekstrakciju liste UDP/TCP adresa
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // Nulkonfiguracioni jasan ili mešani nosač za korišćenje pri kasnijem uspostavljanju veze
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### Transportni nosači

- `PlainCarrier`: direktno korišćenje `HioLink` za jasan UDP/TCP transport.
- `ObfsCarrier`: za svaku UDP/TCP podputanju primenjuje se `ObfsLink`, prilagođeno demultiplexingu zajedničkog porta.
- `AeadCarrier`: usmereni AES-256-GCM nosač, dva skupa ključeva se ekspanzuju jednom i dele preko `Rc` sa svim soketima za probijanje.

### Portovi i profili kandidata

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: vezivanje paralelnih v4/v6 kanala za javnu i prekrivajuću mrežu, uz STUN refleksiju.
- `SharedBootPool`: keš STUN mapiranja demon procesa, pregled lokalnih mrežnih interfejse i portovi za poslušanje; `fetch_refresh` / `apply_refresh` omogućavaju bezbrijeg inkrementalno osvežavanje u pozadini.
- Mapiranje porta preko šluka: pri pokretanju se detektuje podrazumevani šluk, a po RFC 6886 NAT-PMP / RFC 6887 PCP podnose se zahtevi za UDP/TCP zakup, u pozadini se obnavljaju po roku i oslobađaju kod destrukcije. Svaki zahtev ima kratak tajmer; u okruženju bez šluka ili CI se pokretanje ne blokira.

### Uspostavljanje veze, ponovna upotreba i roaming

- `boot_client_p2p` / `boot_server_p2p`: P2P dvostruko-protokolno uspostavljanje veze za jednu sesiju i toplotno agregiranje pozadinskog probijanja.
- `boot_mux_client` / `mux_daemon_spray`: mešano uspostavljanje višestrukih sesija na zajedničkom demon portu, koherentno prskanje simetričnog NAT i istovremeno otvaranje TCP (`obfs_tcp_sim_open`).
- `roam_obfs_udp`: nakon promene mreže, detekcija novim UDP portom i migracija postojeće sesije višestrukih putanja.
