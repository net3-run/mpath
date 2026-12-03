# Duobanda fortranado kaj multivoja lanĉado

`mpath-boot` ekstraktas la konektafluon de multivojaj aplikoj kiel sendependan lanĉŝtraton: STUN-reflektado, kvarvoja konkura fortranado tra publika kaj superreto/laneto, UDP-konkuro, samtempa TCP-malfermo kaj vagado per portŝanĝo post retinterrompo; ĝi servas komune por [msync](https://atomgit.com/net3/mpath/tree/main/msync) kaj [bbb](https://atomgit.com/net3/mpath/tree/main/bbb).

La subŝtrato uzas [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip), [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) kaj [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs).

La kliento konkuras laŭ RFC 8305: post 200 ms ekde la UDP fortranada komenco, ĝi samtempe dialas ĉiujn TCP-kandidatojn; la unua sukceso venkas, kaj kiam UDP estas blokita, oni ne plu atendas la tutan fortranan fenestron. La kandidata profilo unue skanas la lokajn interfacojn; se mankas publika aŭ ULA IPv6, oni superas v6 STUN.

## Uzado kaj interfacoj

```rust
//! Demonstras la konstruadon de komuna porta vido, duobanda kandidata profilo kaj senkonfigura klarteksta/kaŝita portejo.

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
    // Sumigas la komunan kvarvojan UDP-portojn kaj TCP-ajn aŭskultportojn
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // Konstruas fortranan kandidatan profilon laŭ la alflanke videblaj IP-adresoj, kaj eliras la UDP/TCP adreslistojn
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // Senkonfigura klarteksta aŭ kaŝita portejo por poste uzenda konektado
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### Transporta portejo

- `PlainCarrier`: Rektuzas la klartekstajn UDP/TCP transportojn de `HioLink`.
- `ObfsCarrier`: Aplikas `ObfsLink` al ĉiu UDP/TCP subvojo, adapta al komuna porta maluzado.
- `AeadCarrier`: Direktacia AES-256-GCM portejo; la duŝlosa horararo estas etendita nur unufoje kaj disdonita per `Rc` al ĉiuj fortranaj sokeloj.

### Porta puŝo kaj kandidata profilo

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: Ligas la v4/v6 konkursajn kanalojn de publika kaj superreto, kaj plenumas STUN-reflektadon.
- `SharedBootPool`: Kaŝmemoru la STUN-mapadojn de la demona procezo, la lokan retkartan vidon kaj la aŭskultportojn; `fetch_refresh` / `apply_refresh` subtenas senŝlosan fonan inkrementan refreŝigon.
- Porta mapado de la reteja pordo: ĉe lanĉo oni sondas la defaŭltan pordon; laŭ RFC 6886 NAT-PMP / RFC 6887 PCP, oni petas UDP/TCP-prenojn; fone oni renovigas laŭ la preno kaj liberigas ĉe disfaro. Ĉiu peto havas mallongan tempostalon; sen pordo aŭ en CI-medio la lanĉo ne blokiĝas.

### Konektado, reuzado kaj vagado

- `boot_client_p2p` / `boot_server_p2p`: Unu-sesia punktopunktita duobanda konektado kaj fona fortranado kun varma agregado.
- `boot_mux_client` / `mux_daemon_spray`: Multsesia kaŝita konektado sur komuna demonporta; simetria NAT koordina spruado kaj samtempa TCP-malfermo (`obfs_tcp_sim_open`).
- `roam_obfs_udp`: Post retŝanĝo, uzas novan UDP-porton por sondi kaj transloĝi la ekzistantan multivojan sesion.
