# Shpimi i NAT-it me dy stiva dhe nisja shumështigjore

`mpath-boot` e abstrahon procesin e krijimit të lidhjeve për aplikacionet shumështigjore në një shtresë të pavarur nisjeje: reflektim STUN, shpim konkurrent të NAT-it në katër kanale për rrjetin publik dhe rrjetin mbivendosur/të brendshëm, garë UDP, hapje e njëkohshme TCP dhe roaming me ndërrim porte pas shkëputjes së rrjetit, për përdorim të përbashkët nga [msync](https://atomgit.com/net3/mpath/tree/main/msync) dhe [bbb](https://atomgit.com/net3/mpath/tree/main/bbb).

Në themel përdor [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip), [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) dhe [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs).

Klienti kryen ribie konkurrente sipas RFC 8305: 200 ms pas nisjes së shpimit të NAT-it UDP, fillon njëkohësisht lidhjen me të gjithë kandidatët TCP dhe fiton ai që lidhet i pari; kur UDP bllokohet, nuk pret më të skadojë e gjithë dritarja e shpimit të NAT-it. Profili i kandidatëve skanon fillimisht ndërfaqet lokale dhe, kur nuk ka adresë IPv6 publike ose ULA, anashkalon STUN v6.

## Përdorimi dhe ndërfaqet

```rust
//! Demostron ndërtimin e pamjes së përbashkët të portave, profilit të kandidatëve me dy stiva dhe bartësve të tekstit të qartë/të maskuar.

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
    // Mbledh portat e përbashkëta UDP me katër korsi dhe portën dëgjuese TCP
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // Ndërton profilin e kandidatëve për shpimin e NAT-it sipas IP-së së dukshme nga pala tjetër dhe nxjerr listat e adresave UDP/TCP
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // Bartës pa konfigurim, të tekstit të qartë ose të maskuar, për t'u zgjedhur gjatë krijimit të lidhjes më vonë
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### Bartësit e transportit

- `PlainCarrier`: transport UDP/TCP në tekst të qartë duke përdorur drejtpërdrejt `HioLink`.
- `ObfsCarrier`: zbaton `ObfsLink` për çdo nënshtig UDP/TCP, duke u përshtatur me demultipleksimin e portës së përbashkët.
- `AeadCarrier`: bartës AES-256-GCM sipas drejtimit; dy skemat e çelësave zgjerohen vetëm një herë dhe ndahen përmes `Rc` me të gjitha socket-et e shpimit të NAT-it.

### Pishina e portave dhe profili i kandidatëve

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: lidhin kanalet konkurrente v4/v6 për rrjetin publik dhe rrjetin mbivendosur, si dhe kryejnë reflektimin STUN.
- `SharedBootPool`: ruan në cache mapimet STUN të daemon-it, pamjen e ndërfaqeve lokale të rrjetit dhe portat dëgjuese; `fetch_refresh` / `apply_refresh` mbështesin rifreskim incremental në sfond pa kyçje.
- Mapimi i portave në gateway: në nisje kontrollon gateway-in parazgjedhur, kërkon qira UDP/TCP sipas RFC 6886 NAT-PMP / RFC 6887 PCP, i rinon ato në sfond sipas afatit të qirasë dhe i liron gjatë shkatërrimit. Çdo kërkesë ka një skadim të shkurtër; mungesa e gateway-it ose mjedisi CI nuk e bllokon nisjen.

### Krijimi i lidhjeve, multipleksimi dhe roaming-u

- `boot_client_p2p` / `boot_server_p2p`: krijim lidhjesh p2p me dy stiva për një sesion të vetëm dhe grumbullim aktiv i shpimit të NAT-it në sfond.
- `boot_mux_client` / `mux_daemon_spray`: krijim lidhjesh të maskuara me shumë sesione në portën e përbashkët të daemon-it, spërkatje e koordinuar për NAT simetrik dhe hapje e njëkohshme TCP (`obfs_tcp_sim_open`).
- `roam_obfs_udp`: pas ndërrimit të rrjetit, son don me një portë të re UDP dhe migron sesionet ekzistuese shumështigjore.
