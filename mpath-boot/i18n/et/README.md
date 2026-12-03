# Topeltstacki augusteerimine ja mitmesuunaline lähtestamine

`mpath-boot` eraldab mitmesuunalise rakenduse ühenduse loomise protsessi iseseisvaks lähtestamiskihiks: STUN peegeldus, avaliku võrgu ja katkevõrgu/sisemvõrgu neli kanalit paralleelse augusteerimise, UDP reaalajas võitlus, TCP samalajaline avamine ning võrguühenduse katkemisel portide vahetus ja ümberliikumine – seda jagavad nii [msync](https://atomgit.com/net3/mpath/tree/main/msync) kui [bbb](https://atomgit.com/net3/mpath/tree/main/bbb).

Alapakis kasutab [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip), [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) ja [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs).

Klient järgib RFC 8305 paralleelset taandamist: 200 ms pärast UDP augusteerimise käivitamist helistatakse korraga kõigile TCP kandidaatidele; esimene edukas võidab ja kui UDP on blokeeritud, ei oodata täit augusteerimise akeni. Kandidaatprofiili koostamisel skannitakse esmalt kohaliku masina liidesed; avaliku IP või ULA IPv6 puudumisel jäetakse v6 STUN vahele.

## Kasutamine ja liidesed

```rust
//!/ Demodab jagatud porta vaate, topeltstacki kandidaatprofiili ning avatud/segadustatud kandja loomist.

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
    // Kogub jagatud nelja-kanali UDP porte ja TCP kuuldeporte
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // Koostab vastasele nähtavate IP aadresside järgi augusteerimise kandidaatprofiili ning võtab välja UDP/TCP aadresside loendi
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // Edasiseks ühenduse loomiseks valitavad konfigureerimata avatud või segadustatud kandja
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### Kandjad

- `PlainCarrier`: kasutab otse `HioLink` avatud UDP/TCP edastust.
- `ObfsCarrier`: rakendab iga UDP/TCP alamrajale `ObfsLink`, kohandatud jagatud porta demitultiplexeriks.
- `AeadCarrier`: suunaline AES-256-GCM kandja; kaks võtmeajastust laiendatakse üks kord ja jagatakse `Rc` abil kõigile augusteerimise soketitele.

### Portide pool ja kandidaatprofiil

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: seob avaliku võrgu ja katkevõrgu v4/v6 paralleelsed kanalid ning lõpetab STUN peegelduse.
- `SharedBootPool`: salvestab taustaprotsessi STUN kaardistuse, kohaliku võrgukaardi vaate ja kuuldeportide; `fetch_refresh` / `apply_refresh` toetavad lukustuseta taustal toimuvat järgmist uuendamist.
- Värava porta kaardistus: käivitamisel tuvastatakse vaikimisi värav, taotletakse UDP/TCP rendi RFC 6886 NAT-PMP / RFC 6887 PCP kaudu, taustal uuendatakse rendiperioodi järgi ja vabastatakse destrueerimisel. Igal taotlusel on lühike ajastus; värava puudumisel või CI keskkonnas ei takistata lähtestamist.

### Ühenduse loomine, taaskasutamine ja ümberliikumine

- `boot_client_p2p` / `boot_server_p2p`: ühe sessiooni punkti-punkti topeltstacki ühenduse loomine ja tausta augusteerimise kuum kokkupandmine.
- `boot_mux_client` / `mux_daemon_spray`: jagatud taustaprotsessi porta mitme sessiooni segadustatud ühenduse loomine, sümmeetrilise NAT koostöö spray ja TCP samalajaline avamine (`obfs_tcp_sim_open`).
- `roam_obfs_udp`: võrgu vahetamisel uue UDP porta kaudu tuvastamine ja olemasoleva mitmesuunalise sessiooni ümberliikumine.
