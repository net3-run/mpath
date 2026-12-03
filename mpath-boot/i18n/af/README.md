# Dubbelstapel-gatponsing en multipad-opstarring

`mpath-boot` abstraheer die verbindingstigtingproses van multipad-toepassings in 'n onafhanklike opstartlaag: STUN-refleksie, gelyktydige gatponsing oor vier kanale vir die openbare netwerk en oorlegnetwerk/intranet, UDP-wedrenne, gelyktydige TCP-opening en swerwing met poortwisseling ná netwerkverlies, vir gedeelde gebruik deur [msync](https://atomgit.com/net3/mpath/tree/main/msync) en [bbb](https://atomgit.com/net3/mpath/tree/main/bbb).

Die onderliggende laag gebruik [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip), [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) en [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs).

Die kliënt gebruik gelyktydige terugval volgens RFC 8305: 200 ms nadat UDP-gatponsing begin het, word al die TCP-kandidate gelyktydig geskakel en die eerste wat slaag, wen; wanneer UDP geblokkeer word, word nie meer vir die volle gatponsing-venster gewag nie. Die kandidaatprofiel skandeer eers die plaaslike koppelvlakke en slaan v6-STUN oor as daar geen openbare of ULA-IPv6 is nie.

## Gebruik en koppelvlakke

```rust
//! Demonstreer die samestelling van 'n gedeelde poortaansig, dubbelstapel-kandidaatprofiel en klaarteks-/verdoezelde draers.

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
    // Versamel die gedeelde vierbaan-UDP-poorte en die TCP-luisterpoort
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // Bou 'n gatponsing-kandidaatprofiel vir IP's wat vir die teenparty sigbaar is, en onttrek UDP/TCP-adreslyste
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // Geen-konfigurasie-klaarteks- of verdoezelde draers om vir latere verbindingstigting te kies
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### Oordragdraers

- `PlainCarrier`: gebruik `HioLink` se klaarteks-UDP/TCP-oordrag direk.
- `ObfsCarrier`: pas `ObfsLink` op elke UDP/TCP-subpad toe om demultipleksering van gedeelde poorte te akkommodeer.
- `AeadCarrier`: rigtinggebonden AES-256-GCM-draer waarvan albei sleutelskedules net een maal uitgebrei en deur `Rc` met alle gatponsing-sokke gedeel word.

### Poortpoel en kandidaatprofiel

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: bind gelyktydige v4/v6-kanale vir openbare netwerke en oorlegnetwerke en voltooi STUN-refleksie.
- `SharedBootPool`: stoor die agtergrondproses se STUN-afbeeldings, plaaslike netwerkkaartaansig en luisterpoorte in die kas; `fetch_refresh` / `apply_refresh` ondersteun slotvrye inkrementele agtergrondverfrissing.
- Deurgang-poortafbeelding: bespeur die verstekdeurgang by opstart, vra UDP/TCP-huurkontrakte aan volgens RFC 6886 NAT-PMP / RFC 6887 PCP, vernieu hulle in die agtergrond volgens die huurtermyn en stel hulle by vernietiging vry. Elke versoek het 'n kort tydsperke; as daar geen deurgang is nie, of in 'n CI-omgewing, word opstarring nie geblokkeer nie.

### Verbindingstigting, multipleksering en swerwing

- `boot_client_p2p` / `boot_server_p2p`: enkelsessie-punt-tot-punt-dubbelstapelverbindingstigting en vinnige konvergensie van agtergrond-gatponsing.
- `boot_mux_client` / `mux_daemon_spray`: verdoezelde meersessie-verbindingstigting op 'n gedeelde agtergrondprosespoort, gekoördineerde spuit by simmetriese NAT en gelyktydige TCP-opening (`obfs_tcp_sim_open`).
- `roam_obfs_udp`: peil ná 'n netwerkwisseling met 'n nuwe UDP-poort en migreer bestaande multipad-sessies.
