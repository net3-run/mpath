# Dvostruko-stack probijanje rupa i bootstrapping višestrukom putu

`mpath-boot` izdvaja proces uspostave veze za aplikacije s višestrukim putovima u samostalni sloj bootstrappinga: STUN refleksija, paralelno probijanje rupa kroz četiri kanala (javna i overlay/unutarnja mreža), UDP trka, TCP simultano otvaranje i roaming promjene porta pri gubitku veze, zajednički korišten za [msync](https://atomgit.com/net3/mpath/tree/main/msync) i [bbb](https://atomgit.com/net3/mpath/tree/main/bbb).

U osnovi se koriste [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip), [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) i [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs).

Klijent prema RFC 8305 koristi paralelni fallback: 200 ms nakon početka UDP probijanja rupa istovremeno poziva sve TCP kandidate; prvi uspješan pobjeđuje, a kada je UDP blokirano, ne čeka se cijeli prozor probijanja. Profil kandidata prvo skenira lokalna sučelja; ako nema javne ili ULA IPv6 adrese, v6 STUN se preskače.

## Korištenje i sučelja

```rust
//! Demo: izgradnja dijeljenog pregleda portova, dvostruko-stack profil kandidata te plain/obfs nosači.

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
    // Sažetak dijeljenih četiri UDP porta i TCP porta za poslušanje
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // Izgradnja profila probijanja prema vidljivoj IP adresi protu strane te izdvajanje liste UDP/TCP adresa
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // No-config plain ili obfs nosač za odabir pri kasnijoj uspostavi veze
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### Prijenosni nosači

- `PlainCarrier`: direktan plain UDP/TCP prijenos putem `HioLink`.
- `ObfsCarrier`: za svaki UDP/TCP podput primjenjuje `ObfsLink`, prilagođen demultiplexingu dijeljenog porta.
- `AeadCarrier`: smjerski AES-256-GCM nosač, dvije ključne sheme ekspanzaju se samo jednom i dijele preko `Rc` svim socketima za probijanje rupa.

### Pool portova i profil kandidata

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: veže paralelne v4/v6 kanale za javnu i overlay mrežu te završava STUN refleksiju.
- `SharedBootPool`: kešira STUN mapiranje demona, lokalni pregled sučelja i portove za poslušanje; `fetch_refresh` / `apply_refresh` podržava bezblokirajuće pozadinsko inkrementalno osvježavanje.
- Mapiranje portova gatewaya: pri pokretanju detektira default gateway, prema RFC 6886 NAT-PMP / RFC 6887 PCP podnosi zahtjev za UDP/TCP lease, pozadinski obnavlja po roku i oslobađa pri destruktiji. Svaki zahtjev ima kratak timeout; odsutnost gatewayja ili CI okruženje ne blokira bootstrapping.

### Uspostava veze, ponovno korištenje i roaming

- `boot_client_p2p` / `boot_server_p2p`: single-session P2P dvostruko-stack uspostava veze i pozadinsko probijanje rupa uz top konvergenciju.
- `boot_mux_client` / `mux_daemon_spray`: višesesijska obfs uspostava na dijeljenom portu demona, koordinirani spray za simetrični NAT i TCP simultano otvaranje (`obfs_tcp_sim_open`).
- `roam_obfs_udp`: nakon promjene mreže koristi novi UDP port za prokuring i migraciju postojećih višestrukih putova sesija.
